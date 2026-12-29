/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Access to memory that belongs to Phoenix. It uses Rust's default allocator, so everything it allocates is on the process
//! heap and can be resized and freed from here.

use std::{
    arch::asm,
    ffi::c_void,
    sync::{
        OnceLock,
        atomic::{AtomicPtr, Ordering},
    },
};

use minhook::MinHook;
use windows_sys::Win32::System::{
    Diagnostics::Debug::{FlushInstructionCache, ReadProcessMemory},
    LibraryLoader::GetModuleHandleW,
    Memory::{
        GetProcessHeap, HeapAlloc, HeapFree, HeapReAlloc, HeapSize, HeapValidate, PAGE_EXECUTE_READWRITE,
        VirtualProtect,
    },
    Threading::GetCurrentProcess,
};

/// `Vec<T>` or `String`
#[repr(C)]
pub struct RawVec {
    pub capacity: usize,
    pub data: *mut u8,
    pub length: usize,
}

impl RawVec {
    pub fn from_text(text: &str) -> Option<Self> {
        if text.is_empty() {
            return Some(Self { capacity: 0, data: std::ptr::dangling_mut(), length: 0 });
        }
        let data = allocate(text.len())?;
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), data, text.len()) };
        Some(Self { capacity: text.len(), data, length: text.len() })
    }
}

/// Copies memory, or returns nothing if it isn't readable, so that an unexpected layout can't crash Discord.
pub fn read(address: *const u8, length: usize) -> Option<Vec<u8>> {
    let mut buffer = vec![0; length];
    let done = unsafe {
        ReadProcessMemory(GetCurrentProcess(), address.cast(), buffer.as_mut_ptr().cast(), length, std::ptr::null_mut())
    };
    (done != 0).then_some(buffer)
}

/// Whether this is the start of something Phoenix allocated with exactly this size.
pub fn is_block(data: *const u8, size: usize) -> bool {
    unsafe {
        let heap = GetProcessHeap();
        size != 0 && HeapValidate(heap, 0, data.cast()) != 0 && HeapSize(heap, 0, data.cast()) == size
    }
}

pub fn allocate(size: usize) -> Option<*mut u8> {
    let data: *mut u8 = unsafe { HeapAlloc(GetProcessHeap(), 0, size) }.cast();
    (!data.is_null()).then_some(data)
}

/// The old address is only valid if this fails.
pub fn grow(data: *mut u8, size: usize) -> Option<*mut u8> {
    let data: *mut u8 = unsafe { HeapReAlloc(GetProcessHeap(), 0, data.cast(), size) }.cast();
    (!data.is_null()).then_some(data)
}

pub fn free(data: *mut u8) {
    unsafe { HeapFree(GetProcessHeap(), 0, data.cast()) };
}

/// Where an offset of the program is loaded.
pub fn address(offset: usize) -> *mut u8 {
    unsafe { GetModuleHandleW(std::ptr::null()).cast::<u8>().add(offset) }
}

/// Whether an address is somewhere in the loaded program.
pub fn is_in_program(target: usize) -> bool {
    static SIZE: OnceLock<usize> = OnceLock::new();
    let size = SIZE.get_or_init(|| {
        let field = |offset: usize| Some(u32::from_le_bytes(read(address(offset), 4)?.try_into().ok()?) as usize);
        // The headers have the offset of the main one, which has the size
        field(0x3c).and_then(|header| field(header + 80)).unwrap_or(0)
    });
    target.checked_sub(address(0) as usize).is_some_and(|offset| offset < *size)
}

/// Changes two bytes of code in one step, so that other threads see either the old or the new instruction.
pub unsafe fn replace_code(target: *mut u8, from: [u8; 2], to: [u8; 2]) -> Result<(), String> {
    const CACHE_LINE: usize = 64;
    let current = read(target, 2).ok_or("the code isn't readable")?;
    if current == to {
        return Ok(());
    }
    if current != from || target as usize % CACHE_LINE == CACHE_LINE - 1 {
        return Err("the code is not as expected".into());
    }
    unsafe {
        let mut before = 0;
        if VirtualProtect(target.cast(), 2, PAGE_EXECUTE_READWRITE, &mut before) == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        asm!("mov word ptr [{}], {:x}", in(reg) target, in(reg) u16::from_le_bytes(to), options(nostack, preserves_flags));
        VirtualProtect(target.cast(), 2, before, &mut before);
        FlushInstructionCache(GetCurrentProcess(), target.cast(), 2);
    }
    Ok(())
}

/// Replaces the function at an offset of the program. `original` gets a function that does what it did before.
pub fn hook(offset: usize, detour: *mut c_void, original: &AtomicPtr<c_void>) -> Result<(), String> {
    unsafe {
        let target = address(offset).cast::<c_void>();
        let trampoline = MinHook::create_hook(target, detour).map_err(|status| format!("{status:?}"))?;
        original.store(trampoline, Ordering::Release);
        MinHook::enable_hook(target).map_err(|status| format!("{status:?}"))
    }
}
