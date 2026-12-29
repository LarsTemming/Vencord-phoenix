/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! The part of Vencord that runs inside Discord Phoenix. It runs `vencord.js` in QuickJS and lets it see, change and
//! block the requests Phoenix sends to Discord's API, see and change the events Discord
//! sends back, add buttons to messages, translate them, hold the timers that end calls, hide small parts of its
//! interface, and show activities on your profile.

mod activity;
mod codec;
mod engine;
mod events;
mod files;
mod found;
mod history;
mod hover_bar;
mod locate;
mod memory;
mod page;
mod requests;
#[allow(dead_code)]
mod settings;
mod shared;
mod timers;
mod translate;
mod tweaks;

use std::{
    path::Path,
    sync::Once,
    thread::{self, ScopedJoinHandle},
};

use windows_sys::Win32::{
    Foundation::{FILETIME, HMODULE, LPARAM, LRESULT, WPARAM},
    System::{
        LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW},
        SystemInformation::GetSystemTimeAsFileTime,
        Threading::{EVENT_MODIFY_STATE, GetCurrentProcess, GetProcessTimes, OpenEventW, SetEvent},
    },
    UI::WindowsAndMessaging::CallNextHookEx,
};

use found::Known;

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

/// For how many seconds this program has been running.
fn age() -> f64 {
    let mut times = [FILETIME::default(); 5];
    let [created, exited, kernel, user, now] = &mut times;
    unsafe {
        GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user);
        GetSystemTimeAsFileTime(now);
    }
    // In steps of 100 nanoseconds
    let [created, .., now] = times.map(|time| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime));
    now.saturating_sub(created) as f64 / 1e7
}

/// Where everything is in the program, as offsets.
#[derive(Debug)]
struct Found {
    requests: Result<Vec<usize>, String>,
    events: Result<usize, String>,
    history: Result<usize, String>,
    bar: Result<hover_bar::HoverBar, String>,
    timers: Result<timers::Timers, String>,
    counts: Result<tweaks::Counts, String>,
    folders: Result<usize, String>,
    translator: Result<translate::Translator, String>,
    page: Result<page::Found, String>,
}

fn find(program: &Path, known: &Known) -> Found {
    fn join<T>(search: ScopedJoinHandle<Result<T, String>>) -> Result<T, String> {
        search.join().unwrap_or_else(|_| Err("the search failed".into()))
    }

    thread::scope(|scope| {
        let requests = scope.spawn(|| known.get("requests", || requests::find(program)));
        let events = scope.spawn(|| known.get("events", || events::find(program)));
        let history = scope.spawn(|| known.get("history", || history::find(program)));
        let bar = scope.spawn(|| known.get("buttons", || hover_bar::find(program)));
        let timers = scope.spawn(|| known.get("timers", || timers::find(program)));
        let counts = scope.spawn(|| known.get("counts", || tweaks::find_counts(program)));
        let folders = scope.spawn(|| known.get("folders", || tweaks::find_folders(program)));
        let translator = scope.spawn(|| known.get("translator", || translate::find(program)));
        let page = scope.spawn(|| known.get("page", || page::find(program)));
        Found {
            requests: join(requests),
            events: join(events),
            history: join(history),
            bar: join(bar),
            timers: join(timers),
            counts: join(counts),
            folders: join(folders),
            translator: join(translator),
            page: join(page),
        }
    })
}

fn load(library: HMODULE) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let path = files::path(library);
    let folder = path.with_file_name("");
    let known = Known::read(&program, &path);
    let Found { requests, events, history, bar, timers, counts, folders, translator, page } = find(&program, &known);

    let features = engine::Features {
        events: events.is_ok(),
        history: history.is_ok(),
        buttons: bar.is_ok(),
        shift_buttons: bar.as_ref().is_ok_and(|bar| bar.list_buttons.is_some()),
        timers: timers.is_ok(),
        counts: counts.is_ok(),
        folders: folders.is_ok(),
        // A button starts these
        translator: translator.is_ok() && bar.is_ok(),
    };
    engine::start(files::read_bundle(&folder)?, features)?;
    let hooks = requests::install(&requests?)?;
    let mut hooked = format!("{hooks} request function(s)");
    // Most plugins still work without these
    let others = [
        ("events", events.and_then(events::install)),
        ("message history", history.and_then(history::install)),
        ("message buttons", bar.and_then(hover_bar::install)),
        ("timers", timers.and_then(timers::install)),
        ("counts", counts.and_then(tweaks::install_counts)),
        ("folders", folders.and_then(tweaks::install_folders)),
        ("translations", translator.and_then(translate::install)),
    ];
    for (what, result) in others {
        match result {
            Ok(()) => hooked += &format!(", {what}"),
            Err(error) => files::log("warn", &format!("[Loader] Plugins can't use {what}: {error}")),
        }
    }
    match page.and_then(|found| page::install(found, &folder)) {
        Ok(()) => files::log("info", "[Loader] Added Vencord to Discord's settings"),
        Err(error) => files::log("warn", &format!("[Loader] Vencord is not in Discord's settings: {error}")),
    }
    files::log("info", &format!("[Loader] Ready, hooked {hooked}"));
    let searched = match known.save() {
        0 => String::new(),
        count => format!(", after searching this version of Discord for {count} things"),
    };
    files::log("info", &format!("[Loader] This was {:.1} seconds after Discord started{searched}", age()));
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
