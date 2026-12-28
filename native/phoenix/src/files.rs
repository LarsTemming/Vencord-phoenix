/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use windows_sys::Win32::{Foundation::HMODULE, System::LibraryLoader::GetModuleFileNameW};

use crate::shared::{DATA_DIR, save};
pub use crate::shared::{modified, read, wide};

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

/// Where this library and the other files of Vencord are.
pub fn folder(library: HMODULE) -> PathBuf {
    let mut buffer = [0u16; 1024];
    let length = unsafe { GetModuleFileNameW(library, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buffer[..length])).with_file_name("")
}

pub fn read_bundle(folder: &Path) -> Result<String, String> {
    let path = folder.join("vencord.js");
    fs::read_to_string(&path).map_err(|error| format!("could not read {}: {error}", path.display()))
}

pub fn write(name: &str, text: &str) {
    if let Err(error) = save(name, text) {
        log("error", &format!("[Loader] Could not save {name}: {error}"));
    }
}
