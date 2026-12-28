/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Phoenix unpacks everything Discord's gateway sends in one function. This hooks it to see and change events:
//! `fn inflate(&mut self, data: &[u8]) -> Result<Vec<u8>, Error>`.

use std::{
    collections::BTreeSet,
    ffi::c_void,
    panic::catch_unwind,
    path::Path,
    sync::{
        LazyLock, Mutex, Once, RwLock,
        atomic::{AtomicPtr, Ordering},
    },
};

use memchr::memmem;
use minhook::MinHook;
use serde_json::Value;
use windows_sys::Win32::System::{
    LibraryLoader::GetModuleHandleW,
    Memory::{GetProcessHeap, HeapReAlloc, HeapSize, HeapValidate},
};

use crate::{
    codec::{self, Style},
    engine::{self, Verdict},
    files,
    locate::Program,
    memory,
};

const SOURCE: &str = "crates/gateway/src/compression.rs";
/// What compressed data starts with. Only the function that `inflate` calls uses both this and `SOURCE`.
const ZSTD_MAGIC: [u8; 4] = 0xfd2f_b528_u32.to_le_bytes();

/// Event types that a plugin has hooks for. Everything else is left alone without being decoded.
pub static SUBSCRIBED: RwLock<BTreeSet<String>> = RwLock::new(BTreeSet::new());

/// `Result<Vec<u8>, Error>`
#[repr(C)]
struct Output {
    is_error: usize,
    capacity: usize,
    data: *mut u8,
    length: usize,
}

type Inflate = unsafe extern "C-unwind" fn(*mut Output, *mut c_void, *const u8, usize) -> *mut Output;

static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Whether the bytes could be an event of a type that a plugin wants. The type is close to the start or the end.
fn is_wanted(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(128)];
    let end = &bytes[bytes.len().saturating_sub(128)..];
    SUBSCRIBED.read().is_ok_and(|types| {
        types.iter().any(|name| [start, end].iter().any(|part| memmem::find(part, name.as_bytes()).is_some()))
    })
}

/// Returns the bytes to use in place of an event, if a plugin changes it.
fn change(bytes: &[u8]) -> Option<Vec<u8>> {
    static STYLE: LazyLock<Mutex<Style>> = LazyLock::new(Default::default);

    let (mut event, name) = {
        let event = codec::decode(bytes, &mut *STYLE.lock().ok()?)?;
        let name = event.get("t")?.as_str()?.to_owned();
        (event, name)
    };
    if !SUBSCRIBED.read().ok()?.contains(&name) {
        return None;
    }

    let payload = event.get("d").filter(|payload| payload.is_object())?;
    let Verdict::Replace(new) = engine::handle_event(&name, &payload.to_string()) else { return None };
    let Value::Object(new) = serde_json::from_str(&new).ok()? else { return None };
    // Keeps the event's number, which Phoenix needs to continue after connection problems
    event.extend(new);
    codec::encode(event, bytes.first() == Some(&131), &*STYLE.lock().ok()?)
}

unsafe fn inspect(output: *mut Output) -> Option<()> {
    memory::read(output.cast(), size_of::<Output>())?;
    let output = unsafe { &mut *output };
    if output.is_error != 0 || output.length < 2 || output.length > output.capacity {
        return None;
    }

    // Phoenix's vectors are on the process heap, with exactly their capacity as size
    let heap = unsafe { GetProcessHeap() };
    let is_vector = unsafe {
        HeapValidate(heap, 0, output.data.cast()) != 0 && HeapSize(heap, 0, output.data.cast()) == output.capacity
    };
    if !is_vector {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(output.data, output.length) };

    static SEEN: Once = Once::new();
    SEEN.call_once(|| {
        let format = match bytes[0] {
            131 => "ETF",
            b'{' => "JSON",
            _ => "an unknown format",
        };
        files::log("info", &format!("[Loader] Events from Discord reach Vencord as {format}"));
    });

    if !is_wanted(bytes) {
        return None;
    }
    let new = change(bytes)?;
    if new.len() > output.capacity {
        let data = unsafe { HeapReAlloc(heap, 0, output.data.cast(), new.len()) };
        if data.is_null() {
            return None;
        }
        (output.data, output.capacity) = (data.cast(), new.len());
    }
    unsafe { std::ptr::copy_nonoverlapping(new.as_ptr(), output.data, new.len()) };
    output.length = new.len();
    Some(())
}

unsafe extern "C-unwind" fn detour(
    output: *mut Output,
    inflater: *mut c_void,
    data: *const u8,
    length: usize,
) -> *mut Output {
    let original: Inflate = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    let result = unsafe { original(output, inflater, data, length) };

    static FAILED: Once = Once::new();
    if catch_unwind(|| unsafe { inspect(output) }).is_err() {
        FAILED.call_once(|| files::log("error", "[Loader] Could not inspect an event"));
    }
    result
}

/// The offset of `inflate` in the program.
pub fn find(program: &Path) -> Result<usize, String> {
    let program = Program::open(program)?;
    let single = |functions: BTreeSet<usize>, what: &str| match functions.first() {
        Some(&function) if functions.len() == 1 => Ok(function),
        _ => Err(format!("found {} functions that {what} events instead of one", functions.len())),
    };

    let decompress = single(program.functions_from(SOURCE, ZSTD_MAGIC)?, "decompress")?;
    let inflate = single(program.callers(decompress)?, "unpack")?;

    // `inflate` starts by taking the vector at the start of `self`, and leaves an empty one there
    let takes_vector = [&[0x0f, 0x10, 0x02][..], &[0x48, 0xc7, 0x42, 0x08, 1, 0, 0, 0]];
    let start = program.code(inflate, 96).ok_or("the function that unpacks events is incomplete")?;
    if !takes_vector.iter().all(|part| memmem::find(start, part).is_some()) {
        return Err("the function that unpacks events has changed".into());
    }
    Ok(inflate)
}

pub fn install(offset: usize) -> Result<(), String> {
    unsafe {
        let target = GetModuleHandleW(std::ptr::null()).cast::<u8>().add(offset).cast::<c_void>();
        let original = MinHook::create_hook(target, detour as *mut c_void).map_err(|status| format!("{status:?}"))?;
        ORIGINAL.store(original, Ordering::Release);
        MinHook::enable_hook(target).map_err(|status| format!("{status:?}"))
    }
}
