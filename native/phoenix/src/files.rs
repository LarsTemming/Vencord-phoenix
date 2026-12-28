/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use windows_sys::Win32::{Foundation::HMODULE, System::LibraryLoader::GetModuleFileNameW};

/// Holds the settings and the log.
pub static DATA_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    let dir = env::var_os("VENCORD_USER_DATA_DIR").map_or_else(
        || PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("VencordPhoenix"),
        PathBuf::from,
    );
    let _ = fs::create_dir_all(&dir);
    dir
});

static LOG: LazyLock<Mutex<Option<fs::File>>> =
    LazyLock::new(|| Mutex::new(fs::File::create(DATA_DIR.join("vencord.log")).ok()));

pub fn log(level: &str, text: &str) {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs());
    if let Ok(mut log) = LOG.lock()
        && let Some(file) = log.as_mut()
    {
        let _ = writeln!(file, "{seconds} {level:5} {text}");
    }
}

pub fn read(name: &str) -> Option<String> {
    fs::read_to_string(DATA_DIR.join(name)).ok()
}

/// `vencord.js` is next to this library.
pub fn read_bundle(library: HMODULE) -> Result<String, String> {
    let mut buffer = [0u16; 1024];
    let length = unsafe { GetModuleFileNameW(library, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    let path = Path::new(&String::from_utf16_lossy(&buffer[..length])).with_file_name("vencord.js");
    fs::read_to_string(&path).map_err(|error| format!("could not read {}: {error}", path.display()))
}

/// Replaces the file in one step, so that a crash can't leave half of it behind.
pub fn write(name: &str, text: &str) {
    let path = DATA_DIR.join(name);
    let temporary = path.with_extension("tmp");
    if let Err(error) = fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, &path)) {
        log("error", &format!("[Loader] Could not save {name}: {error}"));
    }
}

pub fn modified(name: &str) -> Option<SystemTime> {
    fs::metadata(DATA_DIR.join(name)).and_then(|data| data.modified()).ok()
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
