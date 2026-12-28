/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Finds Discord Phoenix and loads Vencord into it. None of Discord's files are changed.

use std::{
    env,
    path::PathBuf,
    thread::sleep,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, FreeLibrary, HWND, INVALID_HANDLE_VALUE, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
        },
        LibraryLoader::{GetProcAddress, LoadLibraryW},
        Threading::{
            CreateEventW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostThreadMessageW, SetWindowsHookExW,
        UnhookWindowsHookEx, WH_GETMESSAGE, WM_NULL,
    },
};

use crate::shared::wide;

const LIBRARY: &str = "vencord_core.dll";

type Procedure = unsafe extern "system" fn() -> isize;
type HookProcedure = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;

pub struct Window {
    pub process: u32,
    pub thread: u32,
}

fn process_path(process: u32) -> Option<PathBuf> {
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if handle.is_null() {
            return None;
        }
        let found = QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length);
        CloseHandle(handle);
        (found != 0).then(|| String::from_utf16_lossy(&buffer[..length as usize]).into())
    }
}

/// The visible windows of all programs.
pub fn windows() -> Vec<Window> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(window) != 0 {
                let mut process = 0;
                let thread = GetWindowThreadProcessId(window, &mut process);
                (*(list as *mut Vec<Window>)).push(Window { process, thread });
            }
        }
        1
    }

    let mut list = Vec::new();
    unsafe { EnumWindows(Some(add), &raw mut list as LPARAM) };
    list
}

/// Discord's updater installs Phoenix in `Discord/phoenix-<version>`, next to the older app in `app-<version>`.
pub fn is_phoenix(process: u32, folders: &[&str]) -> bool {
    let is_match = |path: PathBuf| {
        let build = path.parent()?;
        let root = build.parent()?;
        let is_known = folders.iter().any(|folder| install_folder(folder).as_deref() == Some(root));
        Some(is_known && build.file_name()?.to_string_lossy().starts_with("phoenix-"))
    };
    process_path(process).and_then(is_match).unwrap_or(false)
}

pub fn install_folder(name: &str) -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join(name))
}

/// Whether Vencord was loaded into a process before. Loading it twice would run every plugin twice.
pub fn has_vencord(process: u32) -> bool {
    unsafe {
        let modules = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, process);
        if modules == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut module: MODULEENTRY32W = std::mem::zeroed();
        module.dwSize = size_of::<MODULEENTRY32W>() as u32;
        let mut has_next = Module32FirstW(modules, &mut module) != 0;
        let mut found = false;
        while has_next && !found {
            let length = module.szModule.iter().position(|&unit| unit == 0).unwrap_or(0);
            found = String::from_utf16_lossy(&module.szModule[..length]).eq_ignore_ascii_case(LIBRARY);
            has_next = Module32NextW(modules, &mut module) != 0;
        }
        CloseHandle(modules);
        found
    }
}

pub fn wait_for(find: impl Fn(&Window) -> bool, time: Duration) -> Option<Window> {
    let end = Instant::now() + time;
    loop {
        if let Some(window) = windows().into_iter().find(&find) {
            return Some(window);
        }
        if Instant::now() > end {
            return None;
        }
        sleep(Duration::from_millis(200));
    }
}

/// Loads Vencord with a window hook, a Windows feature for running a library inside another program's window thread.
pub fn load_into(window: &Window) -> Result<(), String> {
    let library = env::current_exe().map_err(|error| error.to_string())?.with_file_name(LIBRARY);
    let path = wide(&library.to_string_lossy());
    let name = wide(&format!("Local\\VencordPhoenix-{}", window.process));

    unsafe {
        let ready = CreateEventW(std::ptr::null(), 1, 0, name.as_ptr());
        let module = LoadLibraryW(path.as_ptr());
        if module.is_null() {
            return Err(format!("could not load {}: {}", library.display(), std::io::Error::last_os_error()));
        }
        let procedure = GetProcAddress(module, c"vencord_hook".as_ptr().cast()).ok_or("the library is damaged")?;

        let hook = SetWindowsHookExW(
            WH_GETMESSAGE,
            Some(std::mem::transmute::<Procedure, HookProcedure>(procedure)),
            module,
            window.thread,
        );
        if hook.is_null() {
            let error = std::io::Error::last_os_error();
            FreeLibrary(module);
            return Err(format!("Windows refused the hook: {error}"));
        }

        // The hook runs when the thread receives its next message
        PostThreadMessageW(window.thread, WM_NULL, 0, 0);
        let loaded = WaitForSingleObject(ready, 30_000) == WAIT_OBJECT_0;
        UnhookWindowsHookEx(hook);
        // Lets a later build replace the library
        FreeLibrary(module);
        CloseHandle(ready);

        if loaded { Ok(()) } else { Err("Vencord did not start within 30 seconds".into()) }
    }
}
