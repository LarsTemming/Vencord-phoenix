/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Stands in for Discord Phoenix in `pnpm test:phoenixLoader`. It has a window, and sends requests with the same library as
//! Phoenix to a local server. It never contacts Discord.
//!
//! Every line on stdin is a request, `METHOD path body`. The answer is what the server received, or `blocked`.
//! `EVENT hex` unpacks an event instead, and answers with what is left of it. `ACTIVITY` answers with the activity that
//! is shown now, and `DISCONNECT` closes the connection it came from. `FREEZE` and `CRASH` do what they say.

use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener},
    sync::Mutex,
    thread,
};

#[path = r"crates/gateway/src\compression.rs"]
mod compression;

use compression::Inflater;
use reqwest::{Body, Client};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{NamedPipeServer, ServerOptions},
    sync::Notify,
};
use windows_sys::Win32::{
    Foundation::STATUS_HEAP_CORRUPTION,
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetMessageW, PostThreadMessageW, WM_APP, WS_POPUP, WS_VISIBLE,
    },
};

/// Answers with the request's method, path and body.
fn serve(listener: TcpListener) {
    for stream in listener.incoming().flatten() {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            if header.trim().is_empty() {
                break;
            }
            if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();

        let answer = format!("{} {}", line.trim().trim_end_matches(" HTTP/1.1"), String::from_utf8_lossy(&body));
        let response =
            format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}", answer.len());
        reader.into_inner().write_all(response.as_bytes()).unwrap();
    }
}

/// How many connections for activities there have been, and what the current one shows.
static ACTIVITY: Mutex<(u32, Value)> = Mutex::new((0, Value::Null));
static DISCONNECT: Notify = Notify::const_new();

async fn answer_activities(pipe: &mut NamedPipeServer) -> std::io::Result<()> {
    loop {
        let kind = pipe.read_u32_le().await?;
        let mut content = vec![0; pipe.read_u32_le().await? as usize];
        pipe.read_exact(&mut content).await?;
        let content: Value = serde_json::from_slice(&content)?;

        let activity = &content["args"]["activity"];
        let (answer_kind, answer) = match kind {
            0 if content["client_id"] == "0" => (2, json!({ "code": 4000, "message": "Invalid Client ID" })),
            0 => (1, json!({ "cmd": "DISPATCH", "evt": "READY", "nonce": null })),
            1 if activity["state"] == "wrong" => {
                let data = json!({ "code": 4000, "message": "wrong state" });
                (1, json!({ "cmd": content["cmd"], "evt": "ERROR", "data": data, "nonce": content["nonce"] }))
            }
            1 => {
                assert_eq!(content["args"]["pid"], std::process::id());
                ACTIVITY.lock().unwrap().1 = activity.clone();
                (1, json!({ "cmd": content["cmd"], "evt": null, "nonce": content["nonce"] }))
            }
            _ => continue,
        };
        // It also asks if the other side is still there
        for (kind, content) in [(3, json!({})), (answer_kind, answer)] {
            let content = content.to_string();
            pipe.write_u32_le(kind).await?;
            pipe.write_u32_le(content.len() as u32).await?;
            pipe.write_all(content.as_bytes()).await?;
        }
    }
}

/// Stands in for the local connection that Discord has for games.
async fn serve_activities(name: String) {
    loop {
        let mut pipe = ServerOptions::new().create(&name).unwrap();
        pipe.connect().await.unwrap();
        ACTIVITY.lock().unwrap().0 += 1;
        tokio::select! {
            _ = answer_activities(&mut pipe) => {}
            _ = DISCONNECT.notified() => {}
        }
        ACTIVITY.lock().unwrap().1 = Value::Null;
    }
}

fn send_requests(main_thread: u32) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address: SocketAddr = listener.local_addr().unwrap();
    thread::spawn(move || serve(listener));

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    if let Ok(name) = env::var("VENCORD_DISCORD_PIPE") {
        runtime.spawn(serve_activities(format!(r"\\.\pipe\{name}1")));
    }
    let client =
        Client::builder().no_proxy().resolve("discord.com", address).resolve("example.com", address).build().unwrap();

    let mut inflater = Inflater::new();
    for line in std::io::stdin().lines() {
        let line = line.unwrap();
        if let Some(event) = line.strip_prefix("EVENT ") {
            let digits: Vec<u8> = event.trim().chars().map(|digit| digit.to_digit(16).unwrap() as u8).collect();
            let bytes: Vec<u8> = digits.chunks(2).map(|pair| pair[0] << 4 | pair[1]).collect();
            let event = std::hint::black_box(&mut inflater).inflate(&bytes).unwrap();
            println!("{}", event.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
            continue;
        }
        match line.trim() {
            "FREEZE" => {
                unsafe { PostThreadMessageW(main_thread, WM_APP, 0, 0) };
                continue;
            }
            "ACTIVITY" => {
                let (connections, activity) = &*ACTIVITY.lock().unwrap();
                println!("{connections} {activity}");
                continue;
            }
            "DISCONNECT" => {
                DISCONNECT.notify_one();
                continue;
            }
            "CRASH" => std::process::exit(STATUS_HEAP_CORRUPTION),
            _ => {}
        }
        let mut parts = line.splitn(3, ' ');
        let (method, path, body) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap_or_default());
        let url = if path.starts_with('/') {
            format!("http://discord.com:{}/api/v9{path}", address.port())
        } else {
            format!("http://{}", path.replacen('/', &format!(":{}/", address.port()), 1))
        };

        let mut request = client.request(method.parse().unwrap(), url);
        if !body.is_empty() {
            request = request.body(Body::from(body.to_owned()));
        }
        let answer = runtime.block_on(async {
            // Two different callers keep the compiler from merging the hooked function into one of them, like in Phoenix
            let response = if method == "GET" {
                runtime.spawn(request.send()).await
            } else {
                runtime.spawn(client.execute(request.build().unwrap())).await
            };
            match response.unwrap() {
                Ok(response) => response.text().await.unwrap(),
                Err(error) if error.is_builder() => "blocked".into(),
                Err(error) => format!("failed: {error}"),
            }
        });
        println!("{}", answer.trim());
    }
    std::process::exit(0);
}

fn main() {
    let main_thread = unsafe { GetCurrentThreadId() };
    let requests = thread::spawn(move || send_requests(main_thread));
    // Otherwise the test would keep waiting for an answer
    thread::spawn(move || {
        let _ = requests.join();
        std::process::exit(1);
    });

    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let none = std::ptr::null_mut();
    unsafe {
        CreateWindowExW(0, class.as_ptr(), class.as_ptr(), WS_POPUP | WS_VISIBLE, 0, 0, 1, 1, none, none, none, none);
        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, none, 0, 0) > 0 {
            if message.message == WM_APP {
                loop {
                    thread::park();
                }
            }
            DispatchMessageW(&message);
        }
    }
}
