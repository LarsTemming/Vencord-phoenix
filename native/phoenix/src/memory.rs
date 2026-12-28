/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};

/// Copies memory, or returns nothing if it isn't readable, so that an unexpected layout can't crash Discord.
pub fn read(address: *const u8, length: usize) -> Option<Vec<u8>> {
    let mut buffer = vec![0; length];
    let done = unsafe {
        ReadProcessMemory(GetCurrentProcess(), address.cast(), buffer.as_mut_ptr().cast(), length, std::ptr::null_mut())
    };
    (done != 0).then_some(buffer)
}
