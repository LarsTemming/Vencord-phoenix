/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Access to memory that belongs to Phoenix. It uses Rust's default allocator, so everything it allocates is on the process
//! heap and can be resized and freed from here.

use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory,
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
