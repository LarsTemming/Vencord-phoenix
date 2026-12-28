/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Waits for Discord Phoenix to start and loads Vencord into it. Has an icon next to the clock, to open the settings.

use std::{
    collections::BTreeMap,
    env,
    process::Command,
    sync::{LazyLock, Mutex},
    thread,
};

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Shell::{
            NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
            Shell_NotifyIconW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
            DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, LR_DEFAULTCOLOR, MF_STRING,
            PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
            TPM_NONOTIFY, TPM_RETURNCMD, TrackPopupMenu, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP,
            WM_TIMER, WNDCLASSW, WS_POPUP,
        },
    },
};

use crate::{
    ICON,
    discord::{Window, has_vencord, is_phoenix, load_into, windows},
    shared::{DATA_DIR, wide},
};

const CLASS: &str = "VencordPhoenixBackground";
const FOLDERS: [&str; 3] = ["Discord", "DiscordPTB", "DiscordCanary"];
const CLICKED: u32 = WM_APP + 1;

/// Every process with a window, and whether there is nothing left to do for it
static KNOWN: Mutex<BTreeMap<u32, ()>> = Mutex::new(BTreeMap::new());
/// Windows sends this when the taskbar starts again, which loses all icons
static TASKBAR_CREATED: LazyLock<u32> =
    LazyLock::new(|| unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) });

/// The hidden window of the background program that uses the same settings.
fn find() -> Option<HWND> {
    let title = wide(&DATA_DIR.to_string_lossy());
    let window = unsafe { FindWindowW(wide(CLASS).as_ptr(), title.as_ptr()) };
    (!window.is_null()).then_some(window)
}

pub fn stop() {
    if let Some(window) = find() {
        unsafe { PostMessageW(window, WM_CLOSE, 0, 0) };
    }
}

fn copy_text(target: &mut [u16], text: &str) {
    let length = target.len() - 1;
    for (unit, value) in target[..length].iter_mut().zip(text.encode_utf16()) {
        *unit = value;
    }
}

fn icon(window: HWND) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    data
}

fn add_icon(window: HWND) {
    let mut data = icon(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = CLICKED;
    copy_text(&mut data.szTip, "Vencord for Discord Phoenix");
    unsafe {
        data.hIcon = CreateIconFromResourceEx(ICON.as_ptr(), ICON.len() as u32, 1, 0x30000, 32, 32, LR_DEFAULTCOLOR);
        Shell_NotifyIconW(NIM_ADD, &data);
    }
}

fn notify(window: HWND, text: &str) {
    let mut data = icon(window);
    data.uFlags = NIF_INFO;
    data.dwInfoFlags = NIIF_WARNING;
    copy_text(&mut data.szInfoTitle, "Vencord could not load into Discord");
    copy_text(&mut data.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

/// Loads Vencord into every Discord that started since the last time.
fn check(own_window: HWND) {
    let Ok(mut known) = KNOWN.lock() else { return };
    let mut open: BTreeMap<u32, Window> = BTreeMap::new();
    for window in windows() {
        open.entry(window.process).or_insert(window);
    }
    known.retain(|process, ()| open.contains_key(process));

    for (process, window) in open {
        if known.insert(process, ()).is_some() || !is_phoenix(process, &FOLDERS) || has_vencord(process) {
            continue;
        }
        // Takes a few seconds
        let own_window = own_window as usize;
        thread::spawn(move || {
            if let Err(error) = load_into(&window) {
                notify(own_window as HWND, &error);
            }
        });
    }
}

fn open_settings() {
    if let Ok(program) = env::current_exe() {
        let _ = Command::new(program).spawn();
    }
}

fn show_menu(window: HWND) {
    const SETTINGS: i32 = 1;
    const QUIT: i32 = 2;
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, SETTINGS as usize, wide("Vencord settings").as_ptr());
        AppendMenuW(menu, MF_STRING, QUIT as usize, wide("Quit").as_ptr());
        let mut mouse = POINT { x: 0, y: 0 };
        GetCursorPos(&mut mouse);
        // Without this, the menu stays open when clicking somewhere else
        SetForegroundWindow(window);
        let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, mouse.x, mouse.y, 0, window, std::ptr::null());
        DestroyMenu(menu);
        match choice {
            SETTINGS => open_settings(),
            QUIT => {
                DestroyWindow(window);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => check(window),
        CLICKED if lparam as u32 == WM_LBUTTONUP => open_settings(),
        CLICKED if lparam as u32 == WM_RBUTTONUP => show_menu(window),
        WM_DESTROY => unsafe {
            Shell_NotifyIconW(NIM_DELETE, &icon(window));
            PostQuitMessage(0);
        },
        _ if message == *TASKBAR_CREATED => add_icon(window),
        _ => return unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
    0
}

pub fn run() -> Result<(), String> {
    if find().is_some() {
        return Ok(());
    }

    let (class, title) = (wide(CLASS), wide(&DATA_DIR.to_string_lossy()));
    let none = std::ptr::null_mut();
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let mut definition: WNDCLASSW = std::mem::zeroed();
        definition.lpfnWndProc = Some(on_message);
        definition.hInstance = module;
        definition.lpszClassName = class.as_ptr();
        RegisterClassW(&definition);

        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            none,
            none,
            module,
            std::ptr::null(),
        );
        if window.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        add_icon(window);
        check(window);
        SetTimer(window, 1, 1000, None);

        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, none, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}
