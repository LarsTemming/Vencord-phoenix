/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Starts the background program when the user signs in to Windows. It is listed under "Startup apps" in Windows' settings.

use std::{env, io, process::Command};

use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW},
};

use crate::{background, shared::wide};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Vencord for Discord Phoenix";

fn command() -> Result<String, String> {
    let program = env::current_exe().map_err(|error| error.to_string())?;
    Ok(format!("\"{}\" --background", program.display()))
}

pub fn is_on() -> bool {
    let mut buffer = [0u16; 2048];
    let mut size = size_of_val(&buffer) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(NAME).as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let text = String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1).min(buffer.len())]);
    status == ERROR_SUCCESS && command().is_ok_and(|command| command == text)
}

/// Also starts or stops the background program now.
pub fn set(is_on: bool) -> Result<(), String> {
    let (key, name) = (wide(KEY), wide(NAME));
    let status = if is_on {
        let command = wide(&command()?);
        let size = size_of_val(&command[..]) as u32;
        unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, command.as_ptr().cast(), size)
        }
    } else {
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
            status => status,
        }
    };
    if status != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(status as i32).to_string());
    }

    if is_on {
        let program = env::current_exe().map_err(|error| error.to_string())?;
        Command::new(program).arg("--background").spawn().map_err(|error| error.to_string())?;
    } else {
        background::stop();
    }
    Ok(())
}
