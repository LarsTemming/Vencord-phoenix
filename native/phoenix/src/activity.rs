/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Shows activities on your profile, over the local connection that Discord has for games.
//! See <https://docs.discord.com/developers/topics/rpc>.

use std::{
    collections::HashMap,
    env,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    process,
    sync::{
        LazyLock, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use windows_sys::Win32::{
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::Pipes::{GetNamedPipeServerProcessId, PeekNamedPipe},
};

use crate::files;

/// How often it looks whether Discord is still there. It closes the connection when you switch accounts, for example.
const CHECK_INTERVAL: Duration = Duration::from_secs(5);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_LENGTH: u32 = 1 << 20;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;
const INVALID_CLIENT_ID: i64 = 4000;

#[derive(PartialEq)]
struct Activity {
    application: String,
    /// JSON
    content: String,
}

type Change = Option<Activity>;

enum Problem {
    /// Discord isn't ready or closed the connection, so try again later
    Lost,
    /// It would say the same the next time
    Refused(String),
}

impl From<io::Error> for Problem {
    fn from(_: io::Error) -> Self {
        Self::Lost
    }
}

struct Connection {
    pipe: File,
    application: String,
    shown: Option<String>,
}

impl Connection {
    /// Other versions of Discord can be open too, so this looks for the connection of the one that Vencord is in.
    fn open(application: &str) -> Result<Self, Problem> {
        let name = env::var("VENCORD_DISCORD_PIPE").unwrap_or_else(|_| "discord-ipc-".into());
        let is_own = |pipe: &File| {
            let mut server = 0;
            unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut server) != 0 && server == process::id() }
        };
        let pipe = (0..10)
            .filter_map(|number| {
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .security_qos_flags(SECURITY_IDENTIFICATION)
                    .open(format!(r"\\.\pipe\{name}{number}"))
                    .ok()
            })
            .find(is_own)
            .ok_or(Problem::Lost)?;

        let mut connection = Self { pipe, application: application.into(), shown: None };
        connection.send(HANDSHAKE, &json!({ "v": 1, "client_id": application }))?;
        connection.wait_for(|answer| answer["evt"] == "READY")?;
        Ok(connection)
    }

    fn send(&mut self, kind: u32, content: &Value) -> io::Result<()> {
        let content = content.to_string();
        let mut message = Vec::from(kind.to_le_bytes());
        message.extend((content.len() as u32).to_le_bytes());
        message.extend(content.as_bytes());
        self.pipe.write_all(&message)
    }

    /// The number of bytes that can be read without waiting. Fails when Discord closed the connection.
    fn available(&self) -> io::Result<u32> {
        let mut available = 0;
        let none = std::ptr::null_mut();
        match unsafe { PeekNamedPipe(self.pipe.as_raw_handle(), none, 0, none.cast(), &mut available, none.cast()) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(available),
        }
    }

    /// Returns nothing if the message was not for the plugin.
    fn receive(&mut self) -> Result<Option<Value>, Problem> {
        let mut head = [0; 8];
        self.pipe.read_exact(&mut head)?;
        let [kind, length] = [0, 4].map(|at| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]));
        if length > MAX_LENGTH {
            return Err(Problem::Lost);
        }
        let mut content = vec![0; length as usize];
        self.pipe.read_exact(&mut content)?;
        let content: Value = serde_json::from_slice(&content).unwrap_or_default();

        match kind {
            FRAME => Ok(Some(content)),
            PING => {
                self.send(PONG, &content)?;
                Ok(None)
            }
            CLOSE if content["code"] == INVALID_CLIENT_ID => {
                Err(Problem::Refused("the application ID is wrong".into()))
            }
            CLOSE => Err(Problem::Lost),
            _ => Ok(None),
        }
    }

    fn wait_for(&mut self, is_answer: impl Fn(&Value) -> bool) -> Result<(), Problem> {
        let deadline = Instant::now() + ANSWER_TIMEOUT;
        while Instant::now() < deadline {
            if self.available()? < 8 {
                thread::sleep(Duration::from_millis(50));
                continue;
            }
            let Some(answer) = self.receive()? else { continue };
            if answer["evt"] == "ERROR" {
                return Err(Problem::Refused(answer["data"]["message"].as_str().unwrap_or("unknown error").into()));
            }
            if is_answer(&answer) {
                return Ok(());
            }
        }
        Err(Problem::Lost)
    }

    fn show(&mut self, content: &str) -> Result<(), Problem> {
        while self.available()? >= 8 {
            self.receive()?;
        }
        if self.shown.as_deref() == Some(content) {
            return Ok(());
        }

        let activity: Value = serde_json::from_str(content).unwrap_or_default();
        let nonce = "vencord";
        let arguments = json!({ "pid": process::id(), "activity": activity });
        self.send(FRAME, &json!({ "cmd": "SET_ACTIVITY", "args": arguments, "nonce": nonce }))?;
        self.wait_for(|answer| answer["nonce"] == nonce)?;
        self.shown = Some(content.into());
        Ok(())
    }
}

/// Keeps the last activity of a plugin on your profile. Discord removes it when the connection closes.
fn serve(plugin: &str, changes: &Receiver<Change>) {
    let mut wanted: Change = None;
    let mut connection: Option<Connection> = None;

    loop {
        let change = match &wanted {
            None => changes.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(_) => changes.recv_timeout(CHECK_INTERVAL),
        };
        match change {
            Ok(change) => wanted = changes.try_iter().last().unwrap_or(change),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let Some(Activity { application, content }) = &wanted else {
            connection = None;
            continue;
        };

        // Dropped if anything below goes wrong
        let current = connection.take().filter(|connection| connection.application == *application);
        let result = current.map_or_else(|| Connection::open(application), Ok).and_then(|mut connection| {
            connection.show(content)?;
            Ok(connection)
        });
        match result {
            Ok(shown) => connection = Some(shown),
            Err(Problem::Lost) => {}
            Err(Problem::Refused(reason)) => {
                files::log("error", &format!("[{plugin}] Discord doesn't show this activity: {reason}"));
                wanted = None;
            }
        }
    }
}

/// `content` is the activity as JSON, or nothing to remove it.
pub fn set(plugin: String, application: String, content: Option<String>) {
    static PLUGINS: LazyLock<Mutex<HashMap<String, Sender<Change>>>> = LazyLock::new(Default::default);

    let Ok(mut plugins) = PLUGINS.lock() else { return };
    let changes = plugins.entry(plugin.clone()).or_insert_with(|| {
        let (changes, receiver) = channel();
        thread::spawn(move || serve(&plugin, &receiver));
        changes
    });
    let _ = changes.send(content.map(|content| Activity { application, content }));
}
