/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! The part of Vencord that runs inside Discord Phoenix. It runs `vencord.js` in QuickJS and lets it see, change and
//! block the requests Phoenix sends to Discord's API.

mod engine;
mod files;
mod locate;
mod requests;

use std::{sync::Once, thread};

use windows_sys::Win32::{
    Foundation::{HMODULE, LPARAM, LRESULT, WPARAM},
    System::{
        LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW},
        Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent},
    },
    UI::WindowsAndMessaging::CallNextHookEx,
};

/// The launcher registers this as a window hook on Phoenix's main thread, which makes Windows load this library there.
#[unsafe(no_mangle)]
pub extern "system" fn vencord_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    static START: Once = Once::new();
    START.call_once(|| {
        // Windows unloads the library again when the launcher removes its hook, unless it is pinned
        let mut module: HMODULE = std::ptr::null_mut();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN;
        let pinned = unsafe { GetModuleHandleExW(flags, vencord_hook as *const () as *const u16, &mut module) };
        if pinned != 0 {
            let library = module as usize;
            thread::spawn(move || start(library as HMODULE));
        }
    });

    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

fn start(library: HMODULE) {
    let result = files::read_bundle(library).and_then(engine::start).and_then(|()| requests::install());
    match result {
        Ok(hooks) => files::log("info", &format!("[Loader] Ready, {hooks} request function(s) hooked")),
        Err(error) => files::log("error", &format!("[Loader] Vencord could not start: {error}")),
    }

    // Tells the launcher that this library no longer needs its hook
    let name = files::wide(&format!("Local\\VencordPhoenix-{}", std::process::id()));
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if !event.is_null() {
            SetEvent(event);
        }
    }
}
