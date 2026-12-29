/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! What both the library in Discord and the programs outside it use.

use std::{env, fs, io, path::PathBuf, sync::LazyLock, time::SystemTime};

/// Where the loader keeps what it found in Discord, see `found.rs`.
pub const FOUND: &str = "found.json";

/// Holds the settings and the log.
pub static DATA_DIR: LazyLock<PathBuf> = LazyLock::new(|| {
    // Tests must never change the settings of whoever runs them
    if cfg!(test) {
        let dir = env::temp_dir().join(format!("vencord-test-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("tests need a folder");
        return dir;
    }
    let dir = env::var_os("VENCORD_USER_DATA_DIR").map_or_else(
        || PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("VencordPhoenix"),
        PathBuf::from,
    );
    let _ = fs::create_dir_all(&dir);
    dir
});

pub fn read(name: &str) -> Option<String> {
    fs::read_to_string(DATA_DIR.join(name)).ok()
}

/// Replaces the file in one step, so that a crash can't leave half of it behind.
pub fn save(name: &str, text: &str) -> io::Result<()> {
    let path = DATA_DIR.join(name);
    let temporary = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporary, text)?;
    fs::rename(&temporary, &path)
}

pub fn modified(name: &str) -> Option<SystemTime> {
    fs::metadata(DATA_DIR.join(name)).and_then(|data| data.modified()).ok()
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
