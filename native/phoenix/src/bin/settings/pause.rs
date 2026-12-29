/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Keeps Vencord out of Discord after a freeze or crash, so that Discord always opens again. The user ends the pause.

use std::fs;

use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, STATUS_CONTROL_C_EXIT, WAIT_TIMEOUT},
    System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    },
    UI::WindowsAndMessaging::{EnumThreadWindows, IsHungAppWindow},
};

use crate::shared::{DATA_DIR, FOUND, read, save};

/// Has the reason in it, and only exists during a pause
const FILE: &str = "paused.txt";

pub fn reason() -> Option<String> {
    read(FILE)
}

pub fn start(reason: &str) {
    let _ = save(FILE, reason);
    // The next start of Vencord begins a new log
    let _ = fs::copy(DATA_DIR.join("vencord.log"), DATA_DIR.join("vencord-problem.log"));
    // In case that was the problem
    let _ = fs::remove_file(DATA_DIR.join(FOUND));
}

pub fn end() -> Result<(), String> {
    fs::remove_file(DATA_DIR.join(FILE)).map_err(|error| error.to_string())
}

/// Windows calls a window hung when its thread hasn't looked for messages for 5 seconds.
fn is_hung(thread: u32) -> bool {
    unsafe extern "system" fn check(window: HWND, found: LPARAM) -> i32 {
        unsafe {
            if IsHungAppWindow(window) != 0 {
                *(found as *mut bool) = true;
            }
        }
        1
    }

    let mut found = false;
    unsafe { EnumThreadWindows(thread, Some(check), &raw mut found as LPARAM) };
    found
}

/// Waits until the process ends, and returns what went wrong with it, if anything. `thread` has its windows.
pub fn watch(process: u32, thread: u32) -> Option<&'static str> {
    let mut code = 0;
    let mut was_hung = false;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, process);
        if handle.is_null() {
            return None;
        }
        while WaitForSingleObject(handle, 1000) == WAIT_TIMEOUT {
            was_hung = is_hung(thread);
        }
        GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
    }

    // Closing can also take a while when nothing is wrong
    if was_hung && code != 0 {
        return Some("Discord stopped responding while Vencord was loaded.");
    }
    // Windows' own error codes start with C
    let is_crash = code >> 28 == 0xC && code != STATUS_CONTROL_C_EXIT as u32;
    is_crash.then_some("Discord crashed while Vencord was loaded.")
}
