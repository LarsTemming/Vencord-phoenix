/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Phoenix sends its requests with the reqwest library. This hooks the function in it that every request goes through:
//! `fn execute_request(&self, request: Request) -> Pending`.

use std::{
    arch::naked_asm,
    ffi::c_void,
    mem::offset_of,
    panic::catch_unwind,
    sync::{
        Arc, Once,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
};

use minhook::MinHook;
use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory, LibraryLoader::GetModuleHandleW, Threading::GetCurrentProcess,
};

use crate::{
    engine::{self, Verdict},
    files, locate,
};

/// Only `execute_request` uses this text. Phoenix contains two versions of reqwest, so it is found twice.
pub const MARKER: &str = "valid request parts";

const METHODS: [&str; 10] = ["OPTIONS", "GET", "POST", "PUT", "DELETE", "HEAD", "TRACE", "CONNECT", "PATCH", "QUERY"];

/// `reqwest::Request`, as laid out in Phoenix. `examples/stand_in.rs` has the same layout.
#[repr(C)]
struct Request {
    has_body: usize,
    body: Bytes,
    headers: [usize; 12],
    url_capacity: usize,
    url: *mut u8,
    url_length: usize,
    url_parts: [usize; 8],
    method: u8,
    method_name: [usize; 2],
    extensions: usize,
    version: u8,
}

const _: () = assert!(size_of::<Request>() == 0x108 && offset_of!(Request, method) == 0xe0);

/// `bytes::Bytes`
#[repr(C)]
struct Bytes {
    vtable: *const BytesVtable,
    data: *const u8,
    length: usize,
    owner: *const c_void,
}

#[repr(C)]
struct BytesVtable {
    clone: unsafe extern "C" fn(*mut Bytes, *const *const c_void, *const u8, usize) -> *mut Bytes,
    into_vec: unsafe extern "C" fn(*mut [usize; 3], *const c_void, *const u8, usize) -> *mut [usize; 3],
    into_mut: unsafe extern "C" fn(*mut [usize; 4], *const c_void, *const u8, usize) -> *mut [usize; 4],
    is_unique: unsafe extern "C" fn(*const *const c_void) -> bool,
    drop: unsafe extern "C" fn(*const c_void, *const u8, usize),
}

/// Bodies written by plugins belong to this library, so Phoenix has to clone and free them through these functions.
static OWNED: BytesVtable = BytesVtable { clone, into_vec, into_mut, is_unique, drop: release };

unsafe extern "C" fn clone(out: *mut Bytes, owner: *const *const c_void, data: *const u8, length: usize) -> *mut Bytes {
    unsafe {
        let owner = *owner;
        Arc::increment_strong_count(owner.cast::<Vec<u8>>());
        out.write(Bytes { vtable: &OWNED, data, length, owner });
    }
    out
}

// Turning a body into a vector would need Phoenix's own allocator. Nothing on the way to the network does that
unsafe extern "C" fn into_vec(_: *mut [usize; 3], _: *const c_void, _: *const u8, _: usize) -> *mut [usize; 3] {
    files::log("error", "[Loader] Phoenix used a changed request body in an unsupported way");
    std::process::abort()
}

unsafe extern "C" fn into_mut(_: *mut [usize; 4], _: *const c_void, _: *const u8, _: usize) -> *mut [usize; 4] {
    files::log("error", "[Loader] Phoenix used a changed request body in an unsupported way");
    std::process::abort()
}

unsafe extern "C" fn is_unique(_: *const *const c_void) -> bool {
    false
}

unsafe extern "C" fn release(owner: *const c_void, _: *const u8, _: usize) {
    unsafe { Arc::decrement_strong_count(owner.cast::<Vec<u8>>()) }
}

/// Copies memory, or returns nothing if it isn't readable, so that an unexpected layout can't crash Discord.
fn read(address: *const u8, length: usize) -> Option<Vec<u8>> {
    let mut buffer = vec![0; length];
    let done = unsafe {
        ReadProcessMemory(GetCurrentProcess(), address.cast(), buffer.as_mut_ptr().cast(), length, std::ptr::null_mut())
    };
    (done != 0).then_some(buffer)
}

/// The path of a request to Discord's API, like `/channels/123/messages`.
fn api_path(url: &str) -> Option<&str> {
    let (host, path) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?.split_once('/')?;
    let host = host.split(':').next()?;
    if host != "discord.com" && !host.ends_with(".discord.com") {
        return None;
    }

    let (version, path) = path.strip_prefix("api/v")?.split_at_checked(path.strip_prefix("api/v")?.find('/')?)?;
    version.bytes().all(|byte| byte.is_ascii_digit()).then_some(path)
}

/// Plugins never see requests that carry a password or login code.
fn is_private(path: &str, body: &str) -> bool {
    ["/auth/", "/mfa/", "/oauth2/", "/users/@me/mfa/"].iter().any(|prefix| path.starts_with(prefix))
        || ["\"password\"", "\"new_password\"", "\"mfa_code\""].iter().any(|field| body.contains(field))
}

/// The function starts by moving the parts of the request it gets to other places. This checks for the offsets it uses, so
/// that Vencord stays off instead of crashing Discord if an update changes the function.
fn has_known_layout(function: *const u8) -> bool {
    let offsets = [
        offset_of!(Request, url_capacity),
        offset_of!(Request, method),
        offset_of!(Request, extensions),
        offset_of!(Request, version),
    ];
    read(function, 160).is_some_and(|code| {
        offsets.iter().all(|&offset| code.windows(4).any(|bytes| bytes == (offset as u32).to_le_bytes()))
    })
}

unsafe fn inspect(request: *mut Request) -> Option<()> {
    read(request.cast(), size_of::<Request>())?;
    let request = unsafe { &mut *request };
    let method = *METHODS.get(usize::from(request.method))?;
    if !(12..=16_384).contains(&request.url_length) || request.url_length > request.url_capacity {
        return None;
    }

    let url = String::from_utf8(read(request.url, request.url_length)?).ok()?;
    let path = api_path(&url)?;

    static SEEN: Once = Once::new();
    SEEN.call_once(|| files::log("info", "[Loader] Requests to Discord reach Vencord"));

    // Streamed bodies, like file uploads, have no vtable here
    let has_body = request.has_body == 1 && !request.body.vtable.is_null() && request.body.length <= 8 << 20;
    let body =
        if has_body { String::from_utf8(read(request.body.data, request.body.length)?).ok()? } else { String::new() };
    if is_private(path, &body) {
        return None;
    }

    match engine::handle_request(method, path, &body) {
        Verdict::Send => {}
        Verdict::Replace(new) if has_body => {
            let owner = Arc::new(new.into_bytes());
            let (data, length) = (owner.as_ptr(), owner.len());
            let bytes = Bytes { vtable: &OWNED, data, length, owner: Arc::into_raw(owner).cast() };
            // The original body is leaked. Freeing it would depend on more of Phoenix's internals
            unsafe { std::ptr::write(&mut request.body, bytes) };
        }
        Verdict::Replace(_) => files::log("warn", &format!("[Loader] {method} {path} has no body to replace")),
        // Makes the scheme invalid, for which reqwest returns an error without sending anything
        Verdict::Block => unsafe { *request.url.add(3) = b'x' },
    }
    Some(())
}

extern "C" fn before_request(request: *mut Request) {
    static FAILED: AtomicBool = AtomicBool::new(false);
    if catch_unwind(|| unsafe { inspect(request) }).is_err() && !FAILED.swap(true, Ordering::Relaxed) {
        files::log("error", "[Loader] Could not inspect a request");
    }
}

static ORIGINALS: [AtomicPtr<c_void>; 2] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 2];

/// Calls `before_request` and continues with the original function as if nothing happened. The result is returned in two
/// registers, which only works out if the original function returns straight to its caller.
#[unsafe(naked)]
unsafe extern "C" fn detour<const INDEX: usize>() {
    naked_asm!(
        "push rcx",
        "push rdx",
        "sub rsp, 40",
        "mov rcx, rdx",
        "call {before}",
        "add rsp, 40",
        "pop rdx",
        "pop rcx",
        "jmp qword ptr [rip + {originals} + {index} * 8]",
        before = sym before_request,
        originals = sym ORIGINALS,
        index = const INDEX,
    )
}

pub fn install() -> Result<usize, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    let mut functions: Vec<usize> =
        locate::functions_using(&program, MARKER)?.iter().map(|offset| base + offset).collect();
    let found = functions.len();
    functions.retain(|&function| has_known_layout(function as *const u8));
    if functions.is_empty() || functions.len() > ORIGINALS.len() {
        return Err(format!(
            "{} of {found} request functions are usable, so this Discord version is not supported",
            functions.len()
        ));
    }

    let detours = [detour::<0> as *mut c_void, detour::<1> as *mut c_void];
    for ((&function, detour), original) in functions.iter().zip(detours).zip(&ORIGINALS) {
        let target = function as *mut c_void;
        unsafe {
            let trampoline = MinHook::create_hook(target, detour).map_err(|status| format!("{status:?}"))?;
            original.store(trampoline, Ordering::Release);
            MinHook::enable_hook(target).map_err(|status| format!("{status:?}"))?;
        }
    }
    Ok(functions.len())
}
