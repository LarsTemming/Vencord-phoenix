/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Small changes to what Phoenix draws: no counts of friend and message requests, and plain icons on folders.

use std::{
    ffi::c_void,
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering},
    },
};

use iced_x86::Mnemonic;
use memchr::memmem;
use serde::{Deserialize, Serialize};

use crate::{
    locate::{Image, Program, call, calls, function, only},
    memory,
};

/// Makes a button above the direct messages. `count` is in its badge, which isn't there for 0.
type MakeButton = unsafe extern "C-unwind" fn(*mut c_void, u32, bool) -> *mut c_void;
type Count = unsafe extern "C-unwind" fn(*const c_void) -> u32;

const FRIENDS: usize = 0;
const MESSAGES: usize = 1;

static HIDDEN: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
static MAKE_BUTTON: [AtomicPtr<c_void>; 2] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 2];
static COUNT_ALL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static COUNT_FRIENDS: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Offsets from the start of the loaded program.
#[derive(Debug, Deserialize, Serialize)]
pub struct Counts {
    /// For friends and for message requests
    buttons: [usize; 2],
    /// Friend requests and message requests together, for the home button
    all: usize,
    friends: usize,
}

struct Folders {
    /// The jump that skips the small server icons once a folder is open, if it was found
    jump: AtomicUsize,
    is_plain: Mutex<bool>,
}

static FOLDERS: Folders = Folders { jump: AtomicUsize::new(0), is_plain: Mutex::new(false) };

/// `jae`, and `nop; jmp` with the same target
const JUMP_IF_OPEN: [u8; 2] = [0x0f, 0x83];
const JUMP_ALWAYS: [u8; 2] = [0x90, 0xe9];

/// Called by plugins.
pub fn hide_count(count: &str, is_hidden: bool) {
    match count {
        "friendRequests" => HIDDEN[FRIENDS].store(is_hidden, Ordering::Relaxed),
        "messageRequests" => HIDDEN[MESSAGES].store(is_hidden, Ordering::Relaxed),
        _ => {}
    }
}

/// Called by plugins, which can be before `install_folders`.
pub fn use_plain_folders(is_plain: bool) -> Result<(), String> {
    let mut current = FOLDERS.is_plain.lock().map_err(|error| error.to_string())?;
    *current = is_plain;
    update_folders(is_plain)
}

fn update_folders(is_plain: bool) -> Result<(), String> {
    let jump = FOLDERS.jump.load(Ordering::Acquire);
    if jump == 0 {
        return Ok(());
    }
    let (from, to) = if is_plain { (JUMP_IF_OPEN, JUMP_ALWAYS) } else { (JUMP_ALWAYS, JUMP_IF_OPEN) };
    unsafe { memory::replace_code(jump as *mut u8, from, to) }
}

unsafe extern "C-unwind" fn make_button<const INDEX: usize>(
    output: *mut c_void,
    count: u32,
    is_selected: bool,
) -> *mut c_void {
    let original: MakeButton = unsafe { std::mem::transmute(MAKE_BUTTON[INDEX].load(Ordering::Acquire)) };
    let count = if HIDDEN[INDEX].load(Ordering::Relaxed) { 0 } else { count };
    unsafe { original(output, count, is_selected) }
}

unsafe extern "C-unwind" fn count_all(state: *const c_void) -> u32 {
    let count = |function: &AtomicPtr<c_void>| {
        let function: Count = unsafe { std::mem::transmute(function.load(Ordering::Acquire)) };
        unsafe { function(state) }
    };
    match [FRIENDS, MESSAGES].map(|index| HIDDEN[index].load(Ordering::Relaxed)) {
        [false, false] => count(&COUNT_ALL),
        [true, false] => count(&COUNT_ALL).saturating_sub(count(&COUNT_FRIENDS)),
        [false, true] => count(&COUNT_FRIENDS),
        [true, true] => 0,
    }
}

fn search_counts(image: &Image) -> Option<Counts> {
    // mov ebx, r8d; mov edi, edx; mov rsi, rcx, so it gets the arguments of `MakeButton`
    const ARGUMENTS: [u8; 8] = [0x44, 0x89, 0xc3, 0x89, 0xd7, 0x48, 0x89, 0xce];
    // mov [rsi + 0xa0], edi
    const STORE_COUNT: [u8; 6] = [0x89, 0xbe, 0xa0, 0, 0, 0];
    // add eax, edi; mov ecx, u32::MAX; cmovb eax, ecx
    const ADD: [u8; 10] = [0x01, 0xf8, 0xb9, 0xff, 0xff, 0xff, 0xff, 0x0f, 0x42, 0xc1];

    let is_make_button = |&start: &usize| {
        image.function(start).is_some_and(|code| {
            let start = &code[..code.len().min(32)];
            code.len() < 0x100
                && memmem::find(start, &ARGUMENTS).is_some()
                && memmem::find(code, &STORE_COUNT).is_some()
        })
    };
    // Other functions can have the same text
    let find_button = |text: &str| {
        only(image.functions_using(text)?.into_iter().filter_map(|start| {
            let calls = calls(image, start)?;
            Some((only(calls.iter().copied().filter(is_make_button))?, calls))
        }))
    };
    let (friends_button, _) = find_button("dm-friends-row")?;
    let (messages_button, messages_calls) = find_button("dm-message-requests-link")?;

    // Gets the two kinds of friend requests, then the message requests
    let (text, code) = image.all_code()?;
    let is_sum = |&start: &usize| {
        let calls = calls(image, start).filter(|calls| calls.len() == 3);
        calls.is_some_and(|calls| messages_calls.contains(&calls[2]))
            && image.function(start).is_some_and(|code| code.len() < 0x80)
    };
    let sums = memmem::find_iter(code, &ADD).filter_map(|offset| image.function_start(text + offset));
    let all = only(sums.filter(is_sum))?;
    let parts = calls(image, all)?;
    let is_friends = |&start: &usize| {
        image.function(start).is_some_and(|code| code.len() < 0x80)
            && calls(image, start).is_some_and(|calls| calls == parts[..2])
    };
    let friends = only(image.callers(parts[0])?.into_iter().filter(is_friends))?;
    Some(Counts { buttons: [friends_button, messages_button], all, friends })
}

fn search_folders(image: &Image) -> Option<usize> {
    let open_icons = image.functions_using("open-folder-icon")?;
    let folders = image.functions_using("guild-folder-media-badge")?.into_iter().flat_map(|start| {
        let calls = calls(image, start).unwrap_or_default();
        open_icons.iter().filter(move |icon| calls.contains(icon)).map(move |&icon| (start, icon))
    });
    let (folder, open_icon) = only(folders)?;
    let code = function(image, folder)?;

    // The opening animation goes from 0 to 1, and only an open folder has nothing but the open icon
    let jumps = code.iter().enumerate().filter_map(|(index, compare)| {
        // Something can be copied in between, which doesn't change the result
        let jump = code[index + 1..].iter().take(4).find(|i| i.mnemonic() != Mnemonic::Mov)?;
        let compares_with_one = compare.mnemonic() == Mnemonic::Ucomiss
            && compare.is_ip_rel_memory_operand()
            && image.constant(compare.ip_rel_memory_address() as usize, 4) == Some(&1_f32.to_le_bytes());
        let is_jump = image.code(jump.ip() as usize, 2) == Some(&JUMP_IF_OPEN);
        let target = code.iter().skip_while(|i| i.ip() != jump.near_branch_target()).take(16);
        (compares_with_one && is_jump && target.filter_map(call).next() == Some(open_icon))
            .then_some(jump.ip() as usize)
    });
    only(jumps)
}

pub fn find_counts(program: &Path) -> Result<Counts, String> {
    Program::open(program)?.find(search_counts)
}

pub fn find_folders(program: &Path) -> Result<usize, String> {
    Program::open(program)?.find(search_folders)
}

pub fn install_counts(counts: Counts) -> Result<(), String> {
    COUNT_FRIENDS.store(memory::address(counts.friends).cast(), Ordering::Release);
    memory::hook(counts.all, count_all as *mut c_void, &COUNT_ALL)?;
    memory::hook(counts.buttons[FRIENDS], make_button::<FRIENDS> as *mut c_void, &MAKE_BUTTON[FRIENDS])?;
    memory::hook(counts.buttons[MESSAGES], make_button::<MESSAGES> as *mut c_void, &MAKE_BUTTON[MESSAGES])
}

pub fn install_folders(jump: usize) -> Result<(), String> {
    let is_plain = FOLDERS.is_plain.lock().map_err(|error| error.to_string())?;
    FOLDERS.jump.store(memory::address(jump) as usize, Ordering::Release);
    if *is_plain { update_folders(true) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
    };

    use super::*;

    unsafe extern "C-unwind" fn button(output: *mut c_void, count: u32, is_selected: bool) -> *mut c_void {
        unsafe { *output.cast() = (count, is_selected) };
        output
    }

    unsafe extern "C-unwind" fn five(state: *const c_void) -> u32 {
        5 + unsafe { *state.cast::<u32>() }
    }

    unsafe extern "C-unwind" fn two(state: *const c_void) -> u32 {
        2 + unsafe { *state.cast::<u32>() }
    }

    #[test]
    fn hides_counts() {
        for original in &MAKE_BUTTON {
            original.store(button as *mut c_void, Ordering::Release);
        }
        COUNT_ALL.store(five as *mut c_void, Ordering::Release);
        COUNT_FRIENDS.store(two as *mut c_void, Ordering::Release);

        let state = 0_u32;
        let counts = || unsafe {
            let mut made = [(0, false); 2];
            let friends = &raw mut made[FRIENDS];
            assert_eq!(make_button::<FRIENDS>(friends.cast(), 2, true), friends.cast());
            make_button::<MESSAGES>((&raw mut made[MESSAGES]).cast(), 3, false);
            assert_eq!([made[FRIENDS].1, made[MESSAGES].1], [true, false]);
            (made[FRIENDS].0, made[MESSAGES].0, count_all((&raw const state).cast()))
        };
        assert_eq!(counts(), (2, 3, 5));
        hide_count("friendRequests", true);
        assert_eq!(counts(), (0, 3, 3));
        hide_count("messageRequests", true);
        hide_count("unknown", true);
        assert_eq!(counts(), (0, 0, 0));
        hide_count("friendRequests", false);
        assert_eq!(counts(), (2, 0, 2));
        hide_count("messageRequests", false);
        assert_eq!(counts(), (2, 3, 5));
    }

    #[test]
    fn changes_the_icon_of_folders() {
        // xor eax, eax; cmp ecx, 1; jae open; mov al, 1; ret; open: mov al, 2; ret
        const CODE: [u8; 17] = [0x31, 0xc0, 0x83, 0xf9, 1, 0x0f, 0x83, 3, 0, 0, 0, 0xb0, 1, 0xc3, 0xb0, 2, 0xc3];
        let (icon, jump) = unsafe {
            let code = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE).cast::<u8>();
            code.copy_from_nonoverlapping(CODE.as_ptr(), CODE.len());
            let mut before = 0;
            assert_ne!(VirtualProtect(code.cast(), 4096, PAGE_EXECUTE_READ, &mut before), 0);
            (std::mem::transmute::<*mut u8, extern "system" fn(u32) -> u32>(code), code as usize + 5)
        };
        let icons = || [icon(0), icon(1)];
        assert_eq!(icons(), [1, 2]);

        // A plugin can ask for it before the jump is known
        use_plain_folders(true).unwrap();
        assert_eq!(icons(), [1, 2]);
        FOLDERS.jump.store(jump, Ordering::Release);
        for _ in 0..2 {
            use_plain_folders(true).unwrap();
            assert_eq!(icons(), [2, 2]);
        }
        use_plain_folders(false).unwrap();
        assert_eq!(icons(), [1, 2]);

        // Code that isn't what it should be stays as it is
        FOLDERS.jump.store(jump + 1, Ordering::Release);
        assert!(use_plain_folders(true).is_err());
        assert_eq!(icons(), [1, 2]);
    }
}
