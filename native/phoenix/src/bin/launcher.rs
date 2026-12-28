/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Starts Discord Phoenix if needed, and loads Vencord into it.

#[allow(dead_code)]
#[path = "../discord.rs"]
mod discord;
#[allow(dead_code)]
#[path = "../shared.rs"]
mod shared;

use std::{
    env,
    process::{Command, ExitCode},
    time::Duration,
};

use discord::{Window, has_vencord, is_phoenix, load_into, wait_for};

const USAGE: &str = "Usage: vencord-phoenix [--channel stable|ptb|canary] [--pid <process id>]";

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
        let root = discord::install_folder(folder).ok_or("LOCALAPPDATA is not set")?;
        let phoenix = |window: &Window| is_phoenix(window.process, &[folder]);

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

    if has_vencord(window.process) { Ok(()) } else { load_into(&window) }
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
