/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! The part of Vencord that runs inside Discord Phoenix. It runs `vencord.js` in QuickJS and lets it see, change and
//! block the requests Phoenix sends to Discord's API, and see and change the events Discord sends back.

mod codec;
mod engine;
mod events;
mod files;
mod locate;
mod memory;
mod page;
mod requests;
#[allow(dead_code)]
mod settings;
mod shared;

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

fn load(library: HMODULE) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let folder = files::folder(library);
    let (requests, events, page) = thread::scope(|scope| {
        let events = scope.spawn(|| events::find(&program));
        let page = scope.spawn(|| page::find(&program));
        (
            requests::find(&program),
            events.join().unwrap_or_else(|_| Err("the search failed".into())),
            page.join().unwrap_or_else(|_| Err("the search failed".into())),
        )
    });

    engine::start(files::read_bundle(&folder)?, events.is_ok())?;
    let hooks = requests::install(&requests?)?;
    // Only a few plugins need events, so the others still work without them
    let events = events.and_then(events::install);
    if let Err(error) = &events {
        files::log("warn", &format!("[Loader] Plugins can't see events: {error}"));
    }
    match page.and_then(|found| page::install(found, &folder)) {
        Ok(()) => files::log("info", "[Loader] Added Vencord to Discord's settings"),
        Err(error) => files::log("warn", &format!("[Loader] Vencord is not in Discord's settings: {error}")),
    }
    let with_events = if events.is_ok() { " and events" } else { "" };
    files::log("info", &format!("[Loader] Ready, {hooks} request function(s){with_events} hooked"));
    Ok(())
}

fn start(library: HMODULE) {
    if let Err(error) = load(library) {
        files::log("error", &format!("[Loader] Vencord could not start: {error}"));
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
