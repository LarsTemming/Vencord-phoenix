/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! The settings window, and the background program that loads Vencord whenever Discord Phoenix starts.

#![windows_subsystem = "windows"]

mod autostart;
mod background;
#[allow(dead_code)]
#[path = "../../discord.rs"]
mod discord;
mod pause;
#[path = "../../settings.rs"]
mod settings;
#[allow(dead_code)]
#[path = "../../shared.rs"]
mod shared;
mod window;

use std::process::ExitCode;

const ICON: &[u8] = include_bytes!("../../../../../browser/icon.png");

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        [] => window::show(),
        ["--background"] => background::run(true),
        ["--background", "--quiet"] => background::run(false),
        ["--autostart", "on"] => autostart::set(true),
        ["--autostart", "off"] => autostart::set(false),
        _ => Err("Usage: vencord-phoenix-settings [--background [--quiet]] [--autostart on|off]".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
