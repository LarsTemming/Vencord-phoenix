/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Messages from before Discord was opened don't arrive as events, because Phoenix downloads them. It reads every answer of
//! Discord's API in one function. This hooks it to see and change those that are a list of messages:
//! `fn poll(self: Pin<&mut ReadResponse>, context: &mut Context) -> Poll<Result<Response, Error>>`.

use std::{
    ffi::c_void,
    mem::offset_of,
    panic::catch_unwind,
    path::Path,
    sync::{
        Once,
        atomic::{AtomicPtr, Ordering},
    },
};

use memchr::memmem;
use serde_json::{Value, json};

use crate::{
    codec::{self, Style},
    engine::{self, Verdict},
    events::SUBSCRIBED,
    files,
    locate::{Program, only},
    memory::{self, RawVec},
};

const SOURCE: &str = "crates/http/src/transport.rs";

/// Discord has no event for this. Plugins get it as one, with the list as `messages`.
const EVENT: &str = "MESSAGES_LOADED";

const MAX_LENGTH: usize = 8 << 20;

/// What `kind` is if there is no response. Otherwise it is a part of the headers.
const FAILED: i64 = -1;
const PENDING: i64 = -2;

/// `Poll<Result<Response, Error>>`
#[repr(C)]
struct Output {
    kind: i64,
    headers: [usize; 11],
    body: RawVec,
    status: u16,
}

const _: () = assert!(size_of::<Output>() == 0x80 && offset_of!(Output, status) == 0x78);

type Read = unsafe extern "C-unwind" fn(*mut Output, *mut c_void, *mut c_void) -> *mut Output;

static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Whether this could be a list of messages, without decoding it.
fn is_wanted(body: &[u8]) -> bool {
    body.starts_with(b"[{")
        && [&b"\"channel_id\""[..], b"\"author\"", b"\"content\""].iter().all(|key| memmem::find(body, key).is_some())
}

fn is_message(value: &Value) -> bool {
    ["id", "channel_id", "content"].iter().all(|key| value[key].is_string()) && value["author"]["id"].is_string()
}

/// Returns the list to use in place of one with messages, if a plugin changes it.
fn change(body: &[u8], handle: impl FnOnce(&str) -> Verdict) -> Option<Vec<u8>> {
    let mut style = Style::default();
    let mut messages: Value = serde_json::from_slice(body).ok()?;
    messages.as_array()?.iter().all(is_message).then_some(())?;
    codec::protect_integers(&mut messages, "", &mut style);

    let Verdict::Replace(new) = handle(&json!({ "messages": messages }).to_string()) else { return None };
    let mut new = serde_json::from_str::<Value>(&new).ok()?["d"]["messages"].take();
    new.as_array()?.iter().all(is_message).then_some(())?;
    codec::restore_integers(&mut new, "", &style);
    serde_json::to_vec(&new).ok()
}

unsafe fn inspect(output: *mut Output, handle: impl FnOnce(&str) -> Verdict) -> Option<()> {
    memory::read(output.cast(), size_of::<Output>())?;
    let output = unsafe { &mut *output };
    if matches!(output.kind, FAILED | PENDING) || output.status != 200 {
        return None;
    }
    let body = &mut output.body;
    if !(2..=MAX_LENGTH).contains(&body.length)
        || body.length > body.capacity
        || !memory::is_block(body.data, body.capacity)
    {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(body.data, body.length) };

    static SEEN: Once = Once::new();
    SEEN.call_once(|| {
        let format = if matches!(bytes[0], b'{' | b'[') { "JSON" } else { "an unknown format" };
        files::log("info", &format!("[Loader] Answers from Discord reach Vencord as {format}"));
    });

    if !is_wanted(bytes) {
        return None;
    }
    let new = change(bytes, handle)?;
    if new.len() > body.capacity {
        (body.data, body.capacity) = (memory::grow(body.data, new.len())?, new.len());
    }
    unsafe { std::ptr::copy_nonoverlapping(new.as_ptr(), body.data, new.len()) };
    body.length = new.len();
    Some(())
}

unsafe extern "C-unwind" fn detour(output: *mut Output, response: *mut c_void, context: *mut c_void) -> *mut Output {
    let original: Read = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    let result = unsafe { original(output, response, context) };

    if SUBSCRIBED.read().is_ok_and(|types| types.contains(EVENT)) {
        static FAILED: Once = Once::new();
        let handle = |messages: &str| engine::handle_event(EVENT, messages);
        if catch_unwind(|| unsafe { inspect(output, handle) }).is_err() {
            FAILED.call_once(|| files::log("error", "[Loader] Could not inspect an answer"));
        }
    }
    result
}

/// The offset of the function that reads answers in the program.
pub fn find(program: &Path) -> Result<usize, String> {
    // How it writes an `Output`: `mov [rbx + status], r14w`, `mov qword ptr [rbx], PENDING` and `lea rdi, [rbx + 40];
    // ...; mov ecx, 10; rep movsq` for everything between the start and the status
    const STATUS: [u8; 5] = [0x66, 0x44, 0x89, 0x73, offset_of!(Output, status) as u8];
    const PARTS: [&[u8]; 3] = [
        &[0x48, 0xc7, 0x03, 0xfe, 0xff, 0xff, 0xff],
        &[0x48, 0x8d, 0x7b, 0x28],
        &[0xb9, 10, 0, 0, 0, 0xf3, 0x48, 0xa5],
    ];
    let program = Program::open(program)?;
    let functions = program.functions_from(SOURCE, [0x66, 0x44, 0x89, 0x73])?;
    let is_known = |start: &usize| {
        let code = program.function(*start).unwrap_or_default();
        memmem::find_iter(code, &STATUS).count() == 1 && PARTS.iter().all(|part| memmem::find(code, part).is_some())
    };
    only(functions.into_iter().filter(is_known)).ok_or_else(|| "the function that reads answers has changed".into())
}

pub fn install(offset: usize) -> Result<(), String> {
    memory::hook(offset, detour as *mut c_void, &ORIGINAL)
}

#[cfg(test)]
mod tests {
    use std::task::Poll;

    use http::{HeaderMap, HeaderValue};

    use super::*;

    /// Like the one in Phoenix, so that Rust gives it the same layout.
    #[allow(dead_code)]
    struct Response {
        headers: HeaderMap,
        body: Vec<u8>,
        status: u16,
    }

    #[allow(dead_code)]
    enum Error {
        Failed([usize; 4]),
    }

    type Result = Poll<std::result::Result<Response, Error>>;

    fn answer(status: u16, body: &str) -> Result {
        let mut headers = HeaderMap::new();
        headers.insert("content-type", HeaderValue::from_static("application/json"));
        Poll::Ready(Ok(Response { headers, body: body.into(), status }))
    }

    /// What is left of an answer after a plugin did something with it, and what that plugin got.
    fn inspected(mut answer: Result, verdict: Verdict) -> (Option<String>, Option<Value>) {
        let mut seen = None;
        let handle = |messages: &str| {
            seen = serde_json::from_str(messages).ok();
            verdict
        };
        unsafe { inspect((&raw mut answer).cast(), handle) };
        let body = match answer {
            Poll::Ready(Ok(Response { headers, body, .. })) => {
                assert_eq!(headers["content-type"], "application/json");
                Some(String::from_utf8(body).unwrap())
            }
            _ => None,
        };
        (body, seen)
    }

    fn message(content: &str) -> Value {
        json!({ "id": "1", "channel_id": "2", "content": content, "author": { "id": "3" } })
    }

    #[test]
    fn has_the_layout_of_rust() {
        assert_eq!(size_of::<Result>(), size_of::<Output>());
        let mut answer = answer(204, "body");
        let output = unsafe { &*(&raw mut answer).cast::<Output>() };
        assert_eq!((output.status, output.body.length), (204, 4));
        assert_eq!(unsafe { std::slice::from_raw_parts(output.body.data, 4) }, b"body");
        for (other, kind) in [(Poll::Pending, PENDING), (Poll::Ready(Err(Error::Failed([0; 4]))), FAILED)] {
            assert_eq!(unsafe { (&raw const other).cast::<i64>().read() }, kind);
            assert_eq!(inspected(other, Verdict::Send), (None, None));
        }
    }

    #[test]
    fn changes_messages() {
        let mut large = message("hi");
        large["nonce"] = json!(1_234_567_890_123_456_789_u64);
        let body = json!([large, message("é")]).to_string();
        let replace =
            |messages: Value| Verdict::Replace(json!({ "t": EVENT, "d": { "messages": messages } }).to_string());

        // Plugins get large numbers as text, because JavaScript would round them
        let mut seen = json!({ "messages": [large, message("é")] });
        seen["messages"][0]["nonce"] = json!("1234567890123456789");
        assert_eq!(inspected(answer(200, &body), Verdict::Send), (Some(body.clone()), Some(seen.clone())));

        for content in ["", &"longer".repeat(1000)] {
            let mut new = seen["messages"].clone();
            new[0]["content"] = json!(content);
            let (left, _) = inspected(answer(200, &body), replace(new));
            large["content"] = json!(content);
            assert_eq!(serde_json::from_str::<Value>(&left.unwrap()).unwrap(), json!([large, message("é")]));
        }

        // Something that isn't a list of messages never reaches Phoenix
        for wrong in [json!(null), json!([1]), json!([message("a"), {}])] {
            assert_eq!(inspected(answer(200, &body), replace(wrong)).0, Some(body.clone()));
        }
    }

    #[test]
    fn leaves_other_answers_alone() {
        let list = json!([message("hi")]).to_string();
        let mixed = json!([message("hi"), { "id": "1" }]).to_string();
        for (status, body) in
            [(500, &list[..]), (200, "{}"), (200, "[]"), (200, ""), (200, &list[..list.len() - 1]), (200, &mixed)]
        {
            assert_eq!(inspected(answer(status, body), Verdict::Block), (Some(body.into()), None));
        }
    }
}
