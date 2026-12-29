/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Adds buttons to the bar that shows up when you hover over a message, next to those for reactions and editing.
//!
//! Phoenix makes the bar with one function per button. This adds Vencord's right before the last one, "More", with the
//! function that makes all of them, so Phoenix draws them and shows their tooltips. A click becomes a message with the
//! number of the button. Vencord's have numbers that Phoenix doesn't use, and this handles those before Phoenix sees them.
//!
//! It can also show the buttons that Phoenix only has while you hold shift.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, HashMap},
    ffi::c_void,
    panic::catch_unwind,
    path::Path,
    sync::{
        Mutex, Once, OnceLock,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
    time::{Duration, Instant},
};

use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use memchr::memmem;
use serde::{Deserialize, Serialize};
use windows_sys::Win32::{
    Foundation::GlobalFree,
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
    },
    UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
};

use crate::{
    engine, files,
    locate::{Image, Program, calls, function, only, vtables},
    memory,
    shared::wide,
    translate,
};

const TRANSLATE: &str = "Translate";
const REVERT: &str = "Revert Translation";
const COPIED: &str = "Copied!";

/// The number of Phoenix's button "More"
const MORE: u8 = 8;
/// The number of the last of its buttons, "Delete"
const LAST: u8 = 15;
/// Vencord's buttons are numbered from here.
const OURS: u8 = 0xe0;
/// Phoenix also uses the number of a button to show which one the mouse is on, and only knows its own. These are of
/// buttons that are only there while you hold shift, when Vencord's aren't, and then of those that few messages have.
const STAND_INS: [u8; 11] = [9, 10, 11, 12, 13, 14, LAST, 7, 6, 4, 3];

/// How often plugins are asked again about the message that the mouse is on. The bar can be made on every frame.
const REFRESH: Duration = Duration::from_secs(1);
const SHOW_COPIED: Duration = Duration::from_secs(2);

/// Where the state of a bar has the id of its message
const STATE_ID: usize = 0x58;

/// Where it has how many buttons there are that need shift, like those to copy things
const STATE_EXTRAS: usize = 0x28;

/// Where a list of buttons has whether others are shown. Phoenix leaves the reactions and "More" out while you hold shift,
/// and may have "Delete" instead, which could work without asking first.
const LIST_REACTIONS: usize = 0x19;
const LIST_DELETE: usize = 0x1c;
const LIST_MORE: usize = 0x1d;

/// `SmolStr` with a `&'static str`
#[repr(C)]
struct Label {
    kind: u8,
    data: *const u8,
    length: usize,
}

const STATIC: u8 = 24;
const _: () = assert!(size_of::<Label>() == 24);

/// What Phoenix makes the buttons from
#[repr(C)]
struct Context {
    state: *const u8,
    theme: *const c_void,
    message: *const u64,
    active: *const u8,
}

type MakeState = unsafe extern "C-unwind" fn(*mut u8, *const u8, usize, usize, usize, usize, usize, usize) -> *mut u8;
type ListButtons = unsafe extern "C-unwind" fn(*mut u8, *const u8, usize, usize, usize) -> *mut u8;
type AddButton = unsafe extern "C-unwind" fn(*mut c_void, *const u8, *const *const Context) -> *mut c_void;
type MakeButton = unsafe extern "C-unwind" fn(
    *const Context,
    *const u8,
    usize,
    u16,
    *const Label,
    usize,
    usize,
    usize,
) -> *mut c_void;
type Append = unsafe extern "C-unwind" fn(*mut c_void, *mut c_void) -> *mut c_void;
type SetOnClick = unsafe extern "C-unwind" fn(*mut c_void, u64, u8) -> *mut c_void;
type Update = unsafe extern "C-unwind" fn(usize, usize, usize, usize) -> usize;

static MAKE_STATE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static LIST_BUTTONS: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static ADD_MORE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static SET_ON_CLICK: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static UPDATES: [AtomicPtr<c_void>; 2] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 2];

/// Whether buttons that need shift are always there
static SHOW_ALL: AtomicBool = AtomicBool::new(false);

/// What a click on a button becomes
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
struct Click {
    /// Which list of messages it is in, and which one in there
    tag: usize,
    kind: usize,
}

/// Where things are in the version of Phoenix that is running.
#[derive(Debug, Deserialize, Serialize)]
pub struct HoverBar {
    /// Makes the state of a bar from a message
    make_state: usize,
    /// Decides which buttons a bar has. Missing if only this is different than expected
    pub list_buttons: Option<usize>,
    add_more: usize,
    make_button: usize,
    append: usize,
    set_on_click: usize,
    /// Handle the messages from the interface. There can be more than one copy of this function.
    updates: Vec<usize>,
    /// Whether those have another argument before the window
    has_flag: bool,
    click: Click,
    /// Where a message has its id, which the id of its channel comes after
    message_id: usize,
    icons: Icons,
}

#[derive(Deserialize, Serialize)]
struct Icons {
    numbers: HashMap<String, u16>,
    /// The icon of "More", in case Phoenix doesn't have the wanted one
    other: u16,
}

impl std::fmt::Debug for Icons {
    fn fmt(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(formatter, "{} icons", self.numbers.len())
    }
}

impl Icons {
    fn get(&self, name: &str) -> u16 {
        self.numbers.get(name).copied().unwrap_or(self.other)
    }
}

struct Installed {
    make_button: MakeButton,
    append: Append,
    has_flag: bool,
    click: Click,
    message_id: usize,
    icons: Icons,
}

static INSTALLED: OnceLock<Installed> = OnceLock::new();

thread_local! {
    /// The number for the button that is being made
    static NUMBER: Cell<Option<u8>> = const { Cell::new(None) };
}

fn guard<T>(what: impl FnOnce() -> Option<T> + std::panic::UnwindSafe) -> Option<T> {
    static FAILED: Once = Once::new();
    catch_unwind(what).unwrap_or_else(|_| {
        FAILED.call_once(|| files::log("error", "[Loader] Could not add buttons to a message"));
        None
    })
}

/// What a bar doesn't know about its message
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Message {
    channel: u64,
    has_text: bool,
}

/// The messages that were shown last. When the first map is full it replaces the second, to not remember all of them.
#[derive(Default)]
struct Messages {
    new: BTreeMap<u64, Message>,
    old: BTreeMap<u64, Message>,
}

impl Messages {
    const MOST: usize = 10_000;

    fn add(&mut self, id: u64, message: Message) {
        if self.new.len() >= Self::MOST {
            self.old = std::mem::take(&mut self.new);
        }
        self.new.insert(id, message);
    }

    fn get(&self, id: u64) -> Option<Message> {
        self.new.get(&id).or_else(|| self.old.get(&id)).copied()
    }
}

static MESSAGES: Mutex<Messages> = Mutex::new(Messages { new: BTreeMap::new(), old: BTreeMap::new() });

fn known_message(id: u64) -> Option<Message> {
    MESSAGES.lock().ok()?.get(id)
}

/// Something that plugins have to copy for a message
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    label: String,
    icon: String,
}

fn parse_entries(json: &str) -> Option<Vec<Entry>> {
    let list: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = |value: &serde_json::Value| Some(value.as_str()?.to_owned());
    let entries = list.as_array()?.iter().map(|entry| Some(Entry { label: text(&entry[0])?, icon: text(&entry[1])? }));
    entries.collect()
}

fn entries_for(message: u64) -> Option<Vec<Entry>> {
    parse_entries(&engine::message_buttons(message)?)
}

/// The entries for the message the mouse is on, without asking plugins on every frame.
fn recent_entries(message: u64) -> Vec<Entry> {
    static LAST: Mutex<Option<(u64, Instant, Vec<Entry>)>> = Mutex::new(None);
    let Ok(mut last) = LAST.lock() else { return Vec::new() };
    let known = last.take().filter(|(id, ..)| *id == message);
    let (time, entries) = match known {
        Some((_, time, entries)) if time.elapsed() < REFRESH => (time, entries),
        // Plugins that are busy don't make the buttons go away
        known => (Instant::now(), entries_for(message).or(known.map(|(.., entries)| entries)).unwrap_or_default()),
    };
    *last = Some((message, time, entries.clone()));
    entries
}

/// Phoenix keeps texts of buttons for as long as it wants.
fn keep(text: &str) -> &'static str {
    static KEPT: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let Ok(mut kept) = KEPT.lock() else { return "" };
    if let Some(known) = kept.get(text) {
        return known;
    }
    let text: &'static str = text.to_owned().leak();
    kept.insert(text);
    text
}

/// Labels by the number of their button. These stay the same, so that a click can't end up at another button.
static LABELS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn number_of(label: &str) -> Option<u8> {
    let mut labels = LABELS.lock().ok()?;
    let index = labels.iter().position(|known| *known == label).unwrap_or_else(|| {
        labels.push(keep(label));
        labels.len() - 1
    });
    OURS.checked_add(index.try_into().ok()?)
}

fn label_of(number: u8) -> Option<&'static str> {
    LABELS.lock().ok()?.get(usize::from(number.checked_sub(OURS)?)).copied()
}

/// The button that something was just copied with
static JUST_COPIED: Mutex<Option<(u64, u8, Instant)>> = Mutex::new(None);

fn was_just_copied(message: u64, number: u8) -> bool {
    let copied = JUST_COPIED.lock().ok().and_then(|copied| *copied);
    copied.is_some_and(|(id, button, time)| (id, button) == (message, number) && time.elapsed() < SHOW_COPIED)
}

#[derive(Debug, PartialEq, Eq)]
struct Button {
    number: u8,
    key: &'static str,
    label: &'static str,
    icon: u16,
}

fn buttons(message: u64, can_translate: bool, entries: &[Entry], icons: &Icons) -> Vec<Button> {
    let is_translated = translate::is_translated(message);
    let translate = (can_translate || is_translated).then(|| {
        let (label, icon) = if is_translated { (REVERT, "Undo") } else { (TRANSLATE, "Language") };
        Some(Button { number: number_of(TRANSLATE)?, key: "vencord-Translate", label, icon: icons.get(icon) })
    });
    let copies = entries.iter().map(|Entry { label, icon }| {
        let number = number_of(label)?;
        let (shown, icon) = if was_just_copied(message, number) {
            (COPIED, icons.get("CheckmarkLarge"))
        } else {
            (keep(label), icons.get(icon))
        };
        Some(Button { number, key: keep(&format!("vencord-{label}")), label: shown, icon })
    });
    translate.into_iter().chain(copies).flatten().take(STAND_INS.len()).collect()
}

fn word(address: *const u8) -> Option<u64> {
    Some(u64::from_le_bytes(memory::read(address, 8)?.try_into().ok()?))
}

/// The message of a bar that is being made, unless Phoenix's own buttons for shift are in it because you hold that.
unsafe fn message_of(context: *const Context) -> Option<u64> {
    let [state, _, message, _] = *memory::read(context.cast(), size_of::<Context>())?.as_chunks::<8>().0 else {
        return None;
    };
    let [state, message] = [state, message].map(usize::from_le_bytes);
    let id = word(message as *const u8)?;
    let is_expected = word((state + STATE_ID) as *const u8)? == id;
    let has_space = SHOW_ALL.load(Ordering::Relaxed) || word((state + STATE_EXTRAS) as *const u8)? == 0;
    (is_expected && has_space).then_some(id)
}

unsafe extern "C-unwind" fn add_more(
    mut bar: *mut c_void,
    is_shown: *const u8,
    context: *const *const Context,
) -> *mut c_void {
    let original: AddButton = unsafe { std::mem::transmute(ADD_MORE.load(Ordering::Acquire)) };
    if unsafe { *is_shown } == 1
        && let Some(installed) = INSTALLED.get()
    {
        let context = unsafe { *context };
        let buttons = guard(|| {
            let id = unsafe { message_of(context) }?;
            let can_translate = translate::is_on() && known_message(id).is_some_and(|message| message.has_text);
            Some(buttons(id, can_translate, &recent_entries(id), &installed.icons))
        });
        let mut stand_ins = STAND_INS;
        if SHOW_ALL.load(Ordering::Relaxed) {
            // The first of them are there too, and would light up together with Vencord's
            stand_ins.reverse();
        }
        for (button, stand_in) in buttons.into_iter().flatten().zip(stand_ins) {
            let label = Label { kind: STATIC, data: button.label.as_ptr(), length: button.label.len() };
            let (key, length) = (button.key.as_ptr(), button.key.len());
            NUMBER.set(Some(button.number));
            let element =
                unsafe { (installed.make_button)(context, key, length, button.icon, &label, stand_in.into(), 0, 1) };
            NUMBER.set(None);
            bar = unsafe { (installed.append)(bar, element) };
        }
    }
    unsafe { original(bar, is_shown, context) }
}

unsafe extern "C-unwind" fn set_on_click(element: *mut c_void, message: u64, number: u8) -> *mut c_void {
    let original: SetOnClick = unsafe { std::mem::transmute(SET_ON_CLICK.load(Ordering::Acquire)) };
    unsafe { original(element, message, NUMBER.take().unwrap_or(number)) }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn make_state(
    output: *mut u8,
    message: *const u8,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    e: usize,
    f: usize,
) -> *mut u8 {
    let original: MakeState = unsafe { std::mem::transmute(MAKE_STATE.load(Ordering::Acquire)) };
    let state = unsafe { original(output, message, a, b, c, d, e, f) };
    guard(|| unsafe {
        let ids = message.add(INSTALLED.get()?.message_id);
        let (id, channel) = (word(ids)?, word(ids.add(8))?);
        (word(state.add(STATE_ID))? == id).then_some(())?;
        let has_text = translate::has_text(message).unwrap_or(false);
        MESSAGES.lock().ok()?.add(id, Message { channel, has_text });
        Some(())
    });
    state
}

unsafe extern "C-unwind" fn list_buttons(
    list: *mut u8,
    abilities: *const u8,
    has_shift: usize,
    a: usize,
    b: usize,
) -> *mut u8 {
    let original: ListButtons = unsafe { std::mem::transmute(LIST_BUTTONS.load(Ordering::Acquire)) };
    // Only the lowest byte is the argument
    if has_shift as u8 != 0 || !SHOW_ALL.load(Ordering::Relaxed) {
        return unsafe { original(list, abilities, has_shift, a, b) };
    }
    unsafe {
        let result = original(list, abilities, 1, a, b);
        list.add(LIST_REACTIONS).write(1);
        list.add(LIST_DELETE).write(0);
        list.add(LIST_MORE).write(1);
        result
    }
}

pub fn show_all(is_on: bool) {
    SHOW_ALL.store(is_on, Ordering::Relaxed);
}

/// Puts a text on the clipboard.
fn copy(text: &str) -> Option<()> {
    const UNICODE_TEXT: u32 = 13;
    let text: Vec<u16> = text.replace('\0', "").encode_utf16().chain([0]).collect();
    unsafe {
        // Windows wants to know which window the text is from
        let (class, none) = (wide("STATIC"), std::ptr::null_mut());
        let window =
            CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, none, none, none.cast());
        // Another program can have it open for a moment
        let is_open = (0..5).any(|attempt| {
            std::thread::sleep(Duration::from_millis(attempt * 5));
            OpenClipboard(window) != 0
        });
        if !is_open {
            DestroyWindow(window);
            return None;
        }
        let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        let data = if memory.is_null() { memory } else { GlobalLock(memory) };
        let mut is_copied = false;
        if !data.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), data.cast(), text.len());
            GlobalUnlock(memory);
            is_copied = EmptyClipboard() != 0 && !SetClipboardData(UNICODE_TEXT, memory).is_null();
        }
        // Windows owns the memory if that worked
        if !is_copied && !memory.is_null() {
            GlobalFree(memory);
        }
        CloseClipboard();
        DestroyWindow(window);
        is_copied.then_some(())
    }
}

/// The message and number of the button, if this is a click on one of Vencord's.
unsafe fn clicked(message: *const u8, click: Click) -> Option<(u64, u8)> {
    let bytes = memory::read(message, 0x30)?;
    let word = |index: usize| u64::from_le_bytes(bytes.as_chunks::<8>().0[index]);
    let number = bytes[0x28];
    let is_ours = (word(0) as usize, word(1) as usize) == (click.tag, click.kind) && number >= OURS;
    is_ours.then(|| (word(2), number))
}

/// Copies what a plugin gave for a button.
pub fn finish_copy(message: String, label: String, text: String) {
    if copy(&text).is_none() {
        files::log("error", &format!("[Loader] \"{label}\" could not use the clipboard"));
    } else if let (Ok(message), Some(number), Ok(mut copied)) = (message.parse(), number_of(&label), JUST_COPIED.lock())
    {
        *copied = Some((message, number, Instant::now()));
    }
}

/// Returns 0 when it is done with a message, like Phoenix does.
unsafe extern "C-unwind" fn update<const INDEX: usize>(a: usize, b: usize, c: usize, d: usize) -> usize {
    if let Some(installed) = INSTALLED.get() {
        let [window, app, message] = if installed.has_flag { [b, c, d] } else { [a, b, c] };
        if let Some((id, number)) = guard(|| unsafe { clicked(message as *const u8, installed.click) }) {
            let label = label_of(number);
            if label == Some(TRANSLATE) {
                if let Some(message) = known_message(id) {
                    unsafe { translate::toggle(window as *mut c_void, app as *mut c_void, message.channel, id) };
                }
            } else {
                guard(|| {
                    engine::copy(id, label?);
                    Some(())
                });
            }
            return 0;
        }
    }
    let original: Update = unsafe { std::mem::transmute(UPDATES[INDEX].load(Ordering::Acquire)) };
    unsafe { original(a, b, c, d) }
}

/// Numbers of icons are their place in the alphabet. Some consist of layers, which have a name after a dot.
fn icon_numbers(image: &Image) -> Option<HashMap<String, u16>> {
    const START: &[u8] = b"icons/";
    let names: BTreeSet<String> = image
        .find_constant(START)?
        .into_iter()
        .filter_map(|start| {
            let path = image.constant(start + START.len(), 80)?;
            let (name, rest) = path.split_at(path.iter().position(|byte| !byte.is_ascii_alphanumeric())?);
            let layer = rest.get(1..)?.iter().take_while(|byte| byte.is_ascii_lowercase()).count();
            let is_icon = rest.starts_with(b".svg") || rest[0] == b'.' && rest[layer + 1..].starts_with(b".svg");
            (is_icon && !name.is_empty()).then(|| String::from_utf8(name.to_vec()).ok())?
        })
        .collect();
    names.into_iter().enumerate().map(|(number, name)| Some((name, number.try_into().ok()?))).collect()
}

fn is_store(instruction: &Instruction, base: Register, displacement: i64) -> bool {
    instruction.mnemonic() == Mnemonic::Mov
        && instruction.op0_kind() == OpKind::Memory
        && (instruction.memory_base(), instruction.memory_displacement64() as i64) == (base, displacement)
}

/// What the function that runs for a click makes. It has the tag, the kind, the id of the message, the event and the
/// number of the button, which `clicked` reads.
fn click_message(image: &Image, on_click: usize) -> Option<Click> {
    const KINDS: std::ops::Range<u64> = 0x8000_0000_0000_0000..0x8000_0000_0000_0100;
    let code = function(image, on_click)?;
    let is_kind = |instruction: &Instruction| {
        instruction.op1_kind() == OpKind::Immediate64 && KINDS.contains(&instruction.immediate64())
    };
    let load = only(code.iter().enumerate().filter(|(_, instruction)| is_kind(instruction)).map(|(index, _)| index))?;
    let (kind, register) = (code[load].immediate64() as usize, code[load].op0_register());
    let stored = code[load..].iter().find(|instruction| {
        instruction.mnemonic() == Mnemonic::Mov
            && instruction.op0_kind() == OpKind::Memory
            && instruction.op1_kind() == OpKind::Register
            && instruction.op1_register() == register
    })?;
    let start = stored.memory_displacement64() as i64 - 8;
    let at = |offset: i64| code.iter().find(|instruction| is_store(instruction, stored.memory_base(), start + offset));
    let tag = at(0).filter(|instruction| instruction.op1_kind() == OpKind::Immediate32to64)?;
    (at(0x10)?.op1_register().is_gpr64() && at(0x28)?.op1_register().is_gpr8()).then_some(())?;
    Some(Click { tag: tag.immediate32to64() as usize, kind })
}

/// The offset of the id of a message, if this makes the state of a bar from it.
fn message_id(image: &Image, make_state: usize) -> Option<usize> {
    let code = function(image, make_state)?;
    // Some of the state always starts the same, and the id is copied to `STATE_ID`
    let is_state = image.function(make_state)?.windows(7).any(|code| code == [0xc6, 0x86, 0x8a, 0, 0, 0, 0xff]);
    (is_state && code.iter().any(|instruction| is_store(instruction, Register::RSI, STATE_ID as i64))).then_some(())?;

    let channel = code.iter().find(|instruction| {
        instruction.mnemonic() == Mnemonic::Add
            && instruction.op0_register() == Register::RDX
            && instruction.op1_kind() == OpKind::Immediate32to64
    })?;
    let id = usize::try_from(channel.immediate32to64()).ok()?.checked_sub(8)?;
    let loads_id = code.iter().any(|instruction| {
        instruction.mnemonic() == Mnemonic::Mov
            && instruction.op1_kind() == OpKind::Memory
            && instruction.memory_base() == Register::RDI
            && instruction.memory_displacement64() as usize == id
    });
    loads_id.then_some(id)
}

/// The functions that handle messages from the interface, and whether they have another argument first.
fn updates(image: &Image) -> Option<(Vec<usize>, bool)> {
    const SET_FLAG: [u8; 2] = [0xb1, 0x01];
    let mut updates = BTreeSet::new();
    let mut flags = BTreeSet::new();
    for downcast in image.functions_using("discord_desktop_app_api::ui::message_row::MessagesMsg")? {
        for wrapper in image.callers(downcast)? {
            // Gets the message, copies it, handles it and frees what is left
            let steps = calls(image, wrapper)?;
            let copies = steps.get(1).and_then(|&copy| image.function(copy)).is_some_and(|code| code.len() > 1000);
            if copies && steps.len() >= 4 && steps[0] == downcast {
                updates.insert(steps[2]);
                flags.insert(memmem::find(image.function(wrapper)?, &SET_FLAG).is_some());
            }
        }
    }
    ((1..=UPDATES.len()).contains(&updates.len())).then_some(())?;
    Some((updates.into_iter().collect(), only(flags)?))
}

/// The function that decides which buttons a bar has, from the one that makes its state. That uses it for the normal ones
/// and for those with shift.
fn list_buttons_of(image: &Image, make_state: usize) -> Option<usize> {
    // Whether you hold shift, and then the places in the list that `list_buttons` changes
    const PARTS: [&[u8]; 4] = [&[0x45, 0x84, 0xc0], &[0x88, 0x56, 0x19], &[0x88, 0x46, 0x1c], &[0x88, 0x46, 0x1d]];
    let steps = calls(image, make_state)?;
    let twice: BTreeSet<usize> =
        steps.iter().copied().filter(|step| steps.iter().filter(|other| *other == step).count() == 2).collect();
    only(twice.into_iter().filter(|&start| {
        let code = image.function(start).unwrap_or_default();
        PARTS.iter().all(|part| memmem::find_iter(code, part).count() == 1)
    }))
}

fn search(image: &Image) -> Option<HoverBar> {
    let add_more = only(image.functions_using("hover-bar-more")?)?;
    // The label, the button and its name for tests, and adding it to the bar
    let steps = calls(image, add_more)?;
    let (make_button, append) = (*steps.get(1)?, *steps.last()?);
    let steps = calls(image, make_button)?;
    steps.contains(&append).then_some(())?;

    let code = image.function(add_more)?;
    let has_number = |code: &[u8], number: u8| memmem::find(code, &[0xc6, 0x44, 0x24, 0x28, number]).is_some();
    has_number(code, MORE).then_some(())?;
    let all = image.callers(make_button)?;
    all.into_iter().any(|start| image.function(start).is_some_and(|code| has_number(code, LAST))).then_some(())?;

    // mov r9w, icon
    let icon = memmem::find(code, &[0x66, 0x41, 0xb9])? + 3;
    let other = u16::from_le_bytes(code.get(icon..icon + 2)?.try_into().ok()?);
    let numbers = icon_numbers(image)?;
    (numbers.get("MoreHorizontal") == Some(&other)).then_some(())?;

    let listeners: BTreeSet<(usize, usize)> = steps
        .into_iter()
        .flat_map(|step| vtables(image, step, 16).unwrap_or_default().into_iter().map(move |table| (step, table[0])))
        .collect();
    let (set_on_click, on_click) = only(listeners)?;

    let states = image.functions_using("MessageHoverBar")?;
    let (make_state, message_id) =
        only(states.into_iter().filter_map(|start| Some((start, message_id(image, start)?))))?;
    let (updates, has_flag) = updates(image)?;
    Some(HoverBar {
        make_state,
        list_buttons: list_buttons_of(image, make_state),
        add_more,
        make_button,
        append,
        set_on_click,
        updates,
        has_flag,
        click: click_message(image, on_click)?,
        message_id,
        icons: Icons { numbers, other },
    })
}

pub fn find(program: &Path) -> Result<HoverBar, String> {
    Program::open(program)?.find(search)
}

pub fn install(bar: HoverBar) -> Result<(), String> {
    let installed = unsafe {
        Installed {
            make_button: std::mem::transmute::<*mut u8, MakeButton>(memory::address(bar.make_button)),
            append: std::mem::transmute::<*mut u8, Append>(memory::address(bar.append)),
            has_flag: bar.has_flag,
            click: bar.click,
            message_id: bar.message_id,
            icons: bar.icons,
        }
    };
    INSTALLED.set(installed).map_err(|_| "the bar was hooked twice".to_owned())?;

    // The buttons come last, when everything they need is ready
    let detours = [update::<0> as *mut c_void, update::<1> as *mut c_void];
    for ((offset, detour), original) in bar.updates.into_iter().zip(detours).zip(&UPDATES) {
        memory::hook(offset, detour, original)?;
    }
    if let Some(offset) = bar.list_buttons {
        memory::hook(offset, list_buttons as *mut c_void, &LIST_BUTTONS)?;
    }
    memory::hook(bar.make_state, make_state as *mut c_void, &MAKE_STATE)?;
    memory::hook(bar.set_on_click, set_on_click as *mut c_void, &SET_ON_CLICK)?;
    memory::hook(bar.add_more, add_more as *mut c_void, &ADD_MORE)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLICK: Click = Click { tag: 0xab, kind: 0x8000_0000_0000_0047 };

    /// Key, icon, label, number that Phoenix sees, and number for clicks
    type Made = (String, u16, String, usize, u8);

    thread_local! {
        static MADE: std::cell::RefCell<Vec<Made>> = Default::default();
    }

    unsafe fn text(data: *const u8, length: usize) -> String {
        String::from_utf8(unsafe { std::slice::from_raw_parts(data, length) }.to_vec()).unwrap()
    }

    unsafe extern "C-unwind" fn fake_make_button(
        context: *const Context,
        key: *const u8,
        length: usize,
        icon: u16,
        label: *const Label,
        number: usize,
        is_dangerous: usize,
        is_enabled: usize,
    ) -> *mut c_void {
        assert_eq!((is_dangerous, is_enabled), (0, 1));
        let label = unsafe { &*label };
        assert_eq!(label.kind, STATIC);
        let made =
            unsafe { (text(key, length), icon, text(label.data, label.length), number, number.try_into().unwrap()) };
        MADE.with_borrow_mut(|list| list.push(made));
        unsafe { set_on_click(std::ptr::dangling_mut(), *(*context).message, number as u8) }
    }

    unsafe extern "C-unwind" fn fake_set_on_click(element: *mut c_void, _: u64, number: u8) -> *mut c_void {
        MADE.with_borrow_mut(|list| list.last_mut().unwrap().4 = number);
        element
    }

    unsafe extern "C-unwind" fn fake_append(bar: *mut c_void, _: *mut c_void) -> *mut c_void {
        bar.wrapping_byte_add(1)
    }

    unsafe extern "C-unwind" fn fake_more(bar: *mut c_void, _: *const u8, _: *const *const Context) -> *mut c_void {
        bar.wrapping_byte_add(100)
    }

    unsafe extern "C-unwind" fn fake_state(
        output: *mut u8,
        message: *const u8,
        a: usize,
        b: usize,
        c: usize,
        d: usize,
        e: usize,
        f: usize,
    ) -> *mut u8 {
        assert_eq!([a, b, c, d, e, f], [1, 2, 3, 4, 5, 6]);
        unsafe { output.add(STATE_ID).cast::<u64>().write_unaligned(message.cast::<u64>().read_unaligned()) };
        output
    }

    /// Like Phoenix's for a message that you can delete
    unsafe extern "C-unwind" fn fake_list(
        list: *mut u8,
        _: *const u8,
        has_shift: usize,
        a: usize,
        b: usize,
    ) -> *mut u8 {
        assert_eq!((a, b), (4, 5));
        let has_shift = has_shift as u8;
        unsafe {
            list.add(LIST_REACTIONS).write(has_shift ^ 1);
            list.add(LIST_DELETE).write(has_shift);
            list.add(LIST_MORE).write(has_shift ^ 1);
            list.add(LIST_REACTIONS - 1).write(has_shift);
        }
        list
    }

    unsafe extern "C-unwind" fn fake_update(a: usize, b: usize, _: usize, d: usize) -> usize {
        a + b + d
    }

    fn icons() -> Icons {
        let numbers = [("Language", 1), ("Undo", 2), ("CheckmarkLarge", 3), ("Paper", 4)];
        Icons { numbers: numbers.map(|(name, number)| (name.to_owned(), number)).into(), other: 9 }
    }

    #[test]
    fn adds_buttons_before_more() {
        let _alone = translate::tests::alone();
        translate::tests::use_fake_actions();
        ADD_MORE.store(fake_more as *mut c_void, Ordering::Release);
        SET_ON_CLICK.store(fake_set_on_click as *mut c_void, Ordering::Release);
        MAKE_STATE.store(fake_state as *mut c_void, Ordering::Release);
        UPDATES[0].store(fake_update as *mut c_void, Ordering::Release);
        let installed = Installed {
            make_button: fake_make_button,
            append: fake_append,
            has_flag: false,
            click: CLICK,
            message_id: 0,
            icons: icons(),
        };
        assert!(INSTALLED.set(installed).is_ok());

        // The id of the message, that of its channel, and its text
        let content = [&[0; 16][..], "hallo".as_bytes()].concat();
        let message = [20_u64, 456, content.as_ptr() as u64, 5];
        let mut state = [0_u8; 0x90];
        translate::tests::set_text_offset(16);
        unsafe { make_state(state.as_mut_ptr(), message.as_ptr().cast(), 1, 2, 3, 4, 5, 6) };
        assert_eq!(known_message(20), Some(Message { channel: 456, has_text: true }));

        let (id, active) = (20_u64, 0xff_u8);
        let context = Context { state: state.as_ptr(), theme: std::ptr::null(), message: &id, active: &active };
        let make = |is_shown: u8, context: &Context| {
            let bar = unsafe { add_more(std::ptr::null_mut(), &is_shown, &(&raw const *context)) };
            (bar as usize, MADE.with_borrow_mut(std::mem::take))
        };
        assert_eq!(make(1, &context), (100, vec![]));
        translate::set_on(true);
        // Other tests can have added labels
        let translate = number_of(TRANSLATE).unwrap();
        let expected = ("vencord-Translate".to_owned(), 1, TRANSLATE.to_owned(), 9, translate);
        assert_eq!(make(1, &context), (101, vec![expected]));
        assert_eq!(make(0, &context), (100, vec![]));
        // A state of another message means that something is different than expected
        assert_eq!(make(1, &Context { message: &5, ..context }), (100, vec![]));
        let mut with_shift = state;
        with_shift[STATE_EXTRAS] = 8;
        let with_shift = Context { state: with_shift.as_ptr(), ..context };
        assert_eq!(make(1, &with_shift), (100, vec![]));
        show_all(true);
        assert_eq!(make(1, &with_shift).1[0].3, 3);
        show_all(false);

        // Phoenix gets everything but clicks on Vencord's buttons
        let click = |tag: usize, kind: usize, number: u8| {
            let message = [tag, kind, 20, 0, 0, usize::from(number)];
            unsafe { update::<0>(6, 7, message.as_ptr() as usize, 3) }
        };
        assert_eq!(click(CLICK.tag, CLICK.kind, MORE), 16);
        assert_eq!(click(CLICK.tag, CLICK.kind + 1, translate), 16);
        assert_eq!(click(CLICK.tag + 1, CLICK.kind, translate), 16);
        let toggle = || assert_eq!(click(CLICK.tag, CLICK.kind, translate), 0);
        assert_eq!(translate::tests::with_state(0, toggle), (vec![("start", 456, 20)], true));
        // Also without the plugin, because there is no other way back
        translate::set_on(false);
        let expected = ("vencord-Translate".to_owned(), 2, REVERT.to_owned(), 9, translate);
        assert_eq!(make(1, &context), (101, vec![expected]));
        assert_eq!(translate::tests::with_state(2, toggle), (vec![("revert", 456, 20)], false));
        assert_eq!(click(CLICK.tag, CLICK.kind, 0xff), 0);
    }

    #[test]
    fn shows_all_buttons() {
        let _alone = translate::tests::alone();
        LIST_BUTTONS.store(fake_list as *mut c_void, Ordering::Release);
        let list = |has_shift: usize| {
            let mut list = [9_u8; 0x20];
            unsafe { list_buttons(list.as_mut_ptr(), std::ptr::null(), has_shift, 4, 5) };
            // Whether it has those for shift, the reactions, "Delete" and "More"
            [LIST_REACTIONS - 1, LIST_REACTIONS, LIST_DELETE, LIST_MORE].map(|at| list[at])
        };
        // There can be anything above the lowest byte
        let (without, with) = (0xab00, 0xab01);
        assert_eq!([list(without), list(with)], [[0, 1, 0, 1], [1, 0, 1, 0]]);
        show_all(true);
        assert_eq!([list(without), list(with)], [[1, 1, 0, 1], [1, 0, 1, 0]]);
        show_all(false);
    }

    /// On a desktop of its own, which has another clipboard than yours.
    #[test]
    fn copies_text() {
        use std::ptr::null;

        use windows_sys::Win32::System::{
            DataExchange::GetClipboardData,
            StationsAndDesktops::{
                CreateDesktopW, CreateWindowStationW, GetProcessWindowStation, SetProcessWindowStation,
                SetThreadDesktop,
            },
        };

        let _alone = translate::tests::alone();
        const ALL: u32 = 0x1000_0000;
        let text = std::thread::spawn(move || unsafe {
            let yours = GetProcessWindowStation();
            let station = CreateWindowStationW(null(), 0, ALL, null());
            assert!(!station.is_null() && station != yours);
            assert_ne!(SetProcessWindowStation(station), 0);
            let desktop = CreateDesktopW(wide("vencord-test").as_ptr(), null(), null(), 0, ALL, null());
            assert!(!desktop.is_null());
            assert_ne!(SetThreadDesktop(desktop), 0);

            finish_copy("90".into(), "Copy 1".into(), "h\0é😀".into());
            assert_ne!(OpenClipboard(std::ptr::null_mut()), 0);
            let data: *const u16 = GlobalLock(GetClipboardData(13)).cast();
            let text: Vec<u16> = (0..).map(|index| *data.add(index)).take_while(|&unit| unit != 0).collect();
            CloseClipboard();
            SetProcessWindowStation(yours);
            String::from_utf16(&text).unwrap()
        });
        assert_eq!(text.join().unwrap(), "hé😀");
        assert!(was_just_copied(90, number_of("Copy 1").unwrap()));
    }

    #[test]
    fn shows_what_plugins_have() {
        let _alone = translate::tests::alone();
        let json = r#"[["Copy é", "Paper"], ["Copy All", "Unknown"]]"#;
        let entries = parse_entries(json).unwrap();
        assert_eq!(entries[1], Entry { label: "Copy All".into(), icon: "Unknown".into() });
        assert_eq!(parse_entries(r#"[["Copy"]]"#), None);

        let show = |entries: &[Entry]| {
            let made = buttons(77, false, entries, &icons());
            made.into_iter().map(|button| (button.number, button.key, button.label, button.icon)).collect::<Vec<_>>()
        };
        let made = show(&entries);
        let (first, second) = (made[0].0, made[1].0);
        assert_eq!(made, [(first, "vencord-Copy é", "Copy é", 4), (second, "vencord-Copy All", "Copy All", 9)]);
        assert_eq!((label_of(first), label_of(second)), (Some("Copy é"), Some("Copy All")));
        // The number doesn't depend on which others there are
        assert_eq!(show(&entries[1..])[0].0, second);

        *JUST_COPIED.lock().unwrap() = Some((77, second, Instant::now()));
        assert_eq!(show(&entries)[1], (second, "vencord-Copy All", COPIED, 3));
        *JUST_COPIED.lock().unwrap() = Some((78, second, Instant::now()));
        assert_eq!(show(&entries), made);
    }

    #[test]
    fn forgets_old_messages() {
        let mut messages = Messages::default();
        let message = Message { channel: 1, has_text: false };
        for id in 0..Messages::MOST as u64 * 2 + 1 {
            messages.add(id, message);
        }
        assert_eq!(messages.get(0), None);
        assert_eq!(messages.get(Messages::MOST as u64), Some(message));
        assert_eq!(messages.get(Messages::MOST as u64 * 2), Some(message));
    }
}
