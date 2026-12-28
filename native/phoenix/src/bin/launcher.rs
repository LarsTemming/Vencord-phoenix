/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Starts Discord Phoenix and loads Vencord into it with a window hook, a Windows feature for running a library inside
//! another program's window thread. None of Discord's files are changed.

use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread::sleep,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM},
    System::{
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

const USAGE: &str = "Usage: vencord-phoenix [--channel stable|ptb|canary] [--pid <process id>]";

type Procedure = unsafe extern "system" fn() -> isize;
type HookProcedure = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;

struct Window {
    process: u32,
    thread: u32,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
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
fn windows() -> Vec<Window> {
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

/// Discord's updater installs Phoenix in `phoenix-<version>`, next to the older app in `app-<version>`.
fn is_phoenix(path: &Path, root: &Path) -> bool {
    path.parent().is_some_and(|build| {
        build.parent() == Some(root)
            && build.file_name().is_some_and(|name| name.to_string_lossy().starts_with("phoenix-"))
    })
}

fn wait_for(find: impl Fn(&Window) -> bool, time: Duration) -> Option<Window> {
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

fn load_into(window: &Window) -> Result<(), String> {
    let library = env::current_exe().map_err(|error| error.to_string())?.with_file_name("vencord_core.dll");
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
            return Err(format!("Windows refused the hook: {}", std::io::Error::last_os_error()));
        }

        // The hook runs when the thread receives its next message
        PostThreadMessageW(window.thread, WM_NULL, 0, 0);
        let loaded = WaitForSingleObject(ready, 30_000) == WAIT_OBJECT_0;
        UnhookWindowsHookEx(hook);

        if loaded { Ok(()) } else { Err("Vencord did not start within 30 seconds, or was already running".into()) }
    }
}

fn run() -> Result<(), String> {
    let mut folder = "Discord";
    let mut process = None;
    let arguments: Vec<String> = env::args().skip(1).collect();
    for pair in arguments.chunks(2) {
        match [pair[0].as_str(), pair.get(1).map_or("", String::as_str)] {
            ["--channel", "stable"] => folder = "Discord",
            ["--channel", "ptb"] => folder = "DiscordPTB",
            ["--channel", "canary"] => folder = "DiscordCanary",
            ["--pid", id] => process = Some(id.parse::<u32>().map_err(|_| USAGE)?),
            _ => return Err(USAGE.into()),
        }
    }

    let window = if let Some(id) = process {
        wait_for(|window| window.process == id, Duration::from_secs(5)).ok_or("that process has no window")?
    } else {
        let root = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?).join(folder);
        let phoenix = |window: &Window| process_path(window.process).is_some_and(|path| is_phoenix(&path, &root));

        if let Some(window) = wait_for(phoenix, Duration::ZERO) {
            window
        } else {
            let discord = root.join(format!("{folder}.exe"));
            Command::new(&discord)
                .spawn()
                .map_err(|error| format!("could not start {}: {error}", discord.display()))?;
            wait_for(phoenix, Duration::from_secs(60)).ok_or("Discord Phoenix did not open a window")?
        }
    };

    load_into(&window)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("Vencord is running");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
