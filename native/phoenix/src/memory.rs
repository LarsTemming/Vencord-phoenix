/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Access to memory that belongs to Phoenix. It uses Rust's default allocator, so everything it allocates is on the process
//! heap and can be resized and freed from here.

use std::{
    ffi::c_void,
    sync::atomic::{AtomicPtr, Ordering},
};

use minhook::MinHook;
use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory,
    LibraryLoader::GetModuleHandleW,
    Memory::{GetProcessHeap, HeapAlloc, HeapFree, HeapReAlloc, HeapSize, HeapValidate},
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

/// Replaces the function at an offset of the program. `original` gets a function that does what it did before.
pub fn hook(offset: usize, detour: *mut c_void, original: &AtomicPtr<c_void>) -> Result<(), String> {
    unsafe {
        let target = GetModuleHandleW(std::ptr::null()).cast::<u8>().add(offset).cast::<c_void>();
        let trampoline = MinHook::create_hook(target, detour).map_err(|status| format!("{status:?}"))?;
        original.store(trampoline, Ordering::Release);
        MinHook::enable_hook(target).map_err(|status| format!("{status:?}"))
    }
}
