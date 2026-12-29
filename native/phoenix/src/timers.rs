/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Keeps Phoenix from leaving a call by itself.
//!
//! Every timer is a task that sleeps and then leaves or moves. While a timer is held, its task keeps saying that it isn't
//! done. Phoenix still removes the task when you leave the call.

use std::{
    ffi::c_void,
    path::Path,
    sync::atomic::{AtomicBool, AtomicPtr, Ordering},
};

use memchr::memmem;

use crate::{locate::Program, memory};

/// `Future::poll`, which returns whether the task has to wait longer
type Poll = unsafe extern "C-unwind" fn(*mut c_void, *mut c_void) -> bool;

struct Timer {
    /// What Phoenix logs once it fires
    text: &'static str,
    detour: Poll,
}

/// Leaving a private call after three minutes alone
static HOLDS_CALL: AtomicBool = AtomicBool::new(false);
/// Moving to the AFK channel of a server, and leaving from there
static HOLDS_AFK: AtomicBool = AtomicBool::new(false);

static LEAVE_CALL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static MOVE_TO_AFK: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static LEAVE_AFK: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

const TIMERS: [Timer; 3] = [
    Timer { text: "idle call disconnect", detour: leave_call },
    Timer { text: "afk move", detour: move_to_afk },
    Timer { text: "afk disconnect", detour: leave_afk },
];
static ORIGINALS: [&AtomicPtr<c_void>; 3] = [&LEAVE_CALL, &MOVE_TO_AFK, &LEAVE_AFK];

/// Where the functions of the `TIMERS` are.
pub type Timers = [usize; 3];

/// Called by plugins.
pub fn hold(timer: &str, is_held: bool) {
    match timer {
        "dmCall" => HOLDS_CALL.store(is_held, Ordering::Relaxed),
        "guildAfk" => HOLDS_AFK.store(is_held, Ordering::Relaxed),
        _ => {}
    }
}

unsafe fn poll(is_held: &AtomicBool, original: &AtomicPtr<c_void>, task: *mut c_void, context: *mut c_void) -> bool {
    if is_held.load(Ordering::Relaxed) {
        return true;
    }
    let original: Poll = unsafe { std::mem::transmute(original.load(Ordering::Acquire)) };
    unsafe { original(task, context) }
}

unsafe extern "C-unwind" fn leave_call(task: *mut c_void, context: *mut c_void) -> bool {
    unsafe { poll(&HOLDS_CALL, &LEAVE_CALL, task, context) }
}

unsafe extern "C-unwind" fn move_to_afk(task: *mut c_void, context: *mut c_void) -> bool {
    unsafe { poll(&HOLDS_AFK, &MOVE_TO_AFK, task, context) }
}

unsafe extern "C-unwind" fn leave_afk(task: *mut c_void, context: *mut c_void) -> bool {
    unsafe { poll(&HOLDS_AFK, &LEAVE_AFK, task, context) }
}

/// Whether code starts like a task without a result, which first jumps to where it was.
fn is_task(code: &[u8]) -> bool {
    // movzx eax, byte ptr [rcx + state]; lea r8, [table]
    let Some(start) = memmem::find(code, &[0x0f, 0xb6, 0x41]) else { return false };
    let Some(jump) = code.get(start + 4..start + 20) else { return false };
    // movsxd rax, [r8 + rax * 4]; add rax, r8; jmp rax
    jump.starts_with(&[0x4c, 0x8d, 0x05]) && jump[7..] == [0x49, 0x63, 0x04, 0x80, 0x4c, 0x01, 0xc0, 0xff, 0xe0]
}

/// Whether it sleeps first, and returns whether that isn't over yet.
fn sleeps_first(code: &[u8]) -> bool {
    // call sleep; nop; mov ebx, eax; and later mov eax, ebx before returning
    let sleep = memmem::find(code, &[0x90, 0x89, 0xc3]).is_some_and(|end| end > 5 && code[end - 5] == 0xe8);
    sleep && memmem::find(code, &[0x89, 0xd8, 0x48, 0x81, 0xc4]).is_some()
}

pub fn find(program: &Path) -> Result<Timers, String> {
    let program = Program::open(program)?;
    let mut found = [0; 3];
    for (Timer { text, .. }, address) in TIMERS.iter().zip(&mut found) {
        let mut functions = program.functions_using(text)?;
        functions.retain(|&function| {
            program.code(function, 64).is_some_and(is_task) && program.function(function).is_some_and(sleeps_first)
        });
        *address = match functions.first() {
            Some(&function) if functions.len() == 1 => function,
            _ => return Err(format!("found {} functions for \"{text}\" instead of one", functions.len())),
        };
    }
    Ok(found)
}

pub fn install(timers: Timers) -> Result<(), String> {
    for ((Timer { detour, .. }, original), address) in TIMERS.iter().zip(ORIGINALS).zip(timers) {
        memory::hook(address, *detour as *mut c_void, original)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C-unwind" fn finish(task: *mut c_void, _: *mut c_void) -> bool {
        unsafe { *task.cast::<u32>() += 1 };
        false
    }

    #[test]
    fn holds_timers() {
        for original in ORIGINALS {
            original.store(finish as *mut c_void, Ordering::Release);
        }
        let mut finished = 0_u32;
        let mut poll_all = || {
            let context = std::ptr::null_mut();
            TIMERS.map(|timer| unsafe { (timer.detour)((&raw mut finished).cast(), context) })
        };

        assert_eq!(poll_all(), [false, false, false]);
        hold("dmCall", true);
        assert_eq!(poll_all(), [true, false, false]);
        hold("guildAfk", true);
        hold("unknown", true);
        assert_eq!(poll_all(), [true, true, true]);
        hold("dmCall", false);
        hold("guildAfk", false);
        assert_eq!(poll_all(), [false, false, false]);
        assert_eq!(finished, 8);
    }
}
