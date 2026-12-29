/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Adds a submenu to the menu of a message, with texts to copy.
//!
//! Phoenix describes this menu as groups of `Kind`s, and turns each into an entry. One kind is a submenu, "Message
//! Details", which has a list of things to copy for messages with emojis. This adds that kind to messages that don't have
//! it, and adds to the list. Phoenix does the rest, like drawing it and copying the text.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    ffi::c_void,
    panic::catch_unwind,
    path::Path,
    sync::{
        Mutex, Once, OnceLock,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
};

use memchr::memmem;

use crate::{
    engine, files,
    locate::Program,
    memory::{self, RawVec},
};

const TITLE: &str = "Vencord";

/// One of the entries in a menu. The first byte says which.
type Kind = [u8; 16];

/// `std::vec::IntoIter<Kind>`, and what the entries are made from
#[repr(C)]
struct Kinds {
    buffer: *mut Kind,
    next: *mut Kind,
    capacity: usize,
    end: *mut Kind,
    context: *const Context,
}

/// References to parts of the message and the app
type Context = [usize; 16];
const CONTEXT_TARGET: usize = 5;
const CONTEXT_MESSAGE_ID: usize = 8;

/// What was clicked in the message. There is a value for nothing in particular, for which the submenu's list is empty.
#[repr(C)]
struct Target(u64, [u64; 7]);
static NO_TARGET: Target = Target(0x8000_0000_0000_0001, [0; 7]);

#[repr(C)]
struct Item {
    action: usize,
    text: RawVec,
    label: RawVec,
    id: &'static str,
    icon: u16,
}

const COPY: usize = 0;
const _: () = assert!(size_of::<Item>() == 80);

type MakeEntries = unsafe extern "C-unwind" fn(*mut c_void, *mut Kinds) -> *mut c_void;
type MakeEntry = unsafe extern "C-unwind" fn(*mut c_void, *const c_void, *const Kind) -> *mut c_void;
type MakeItems = unsafe extern "C-unwind" fn(*mut RawVec, *const Target, u64, *mut c_void, *mut c_void) -> *mut RawVec;
type MakeLabel = unsafe extern "C-unwind" fn(*mut RawVec, *const Kind) -> *mut RawVec;

static MAKE_ENTRIES: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static MAKE_ENTRY: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static MAKE_ITEMS: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static MAKE_LABEL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Where things are in the version of Phoenix that is running.
#[derive(Clone, Debug)]
pub struct Menus {
    make_entries: usize,
    make_entry: usize,
    make_items: usize,
    make_label: usize,
    /// The kinds of "Copy Message Link", which every message has, and "Message Details"
    link: u8,
    details: u8,
    icon: u16,
    /// Whether `make_entry` gets a pointer to the context, and not one to such a pointer
    is_direct: bool,
}

/// How the compiler made `make_entry` differs between versions.
struct Layout {
    /// Keeps the context in a register
    keeps_context: &'static [u8],
    /// Loads the target from it, and compares that with the value for no target
    loads_target: [u8; 8],
    is_direct: bool,
}

const TARGET_OFFSET: u8 = (CONTEXT_TARGET * 8) as u8;
const LAYOUTS: [Layout; 2] = [
    // mov r13, [rdx]; mov rbx, [r13 + target]
    Layout {
        keeps_context: &[0x4c, 0x8b, 0x2a],
        loads_target: [0x49, 0x8b, 0x5d, TARGET_OFFSET, 0x48, 0x83, 0x3b, 0xfe],
        is_direct: false,
    },
    // mov rbx, rdx; mov rdx, [rbx + target]
    Layout {
        keeps_context: &[0x48, 0x89, 0xd3],
        loads_target: [0x48, 0x8b, 0x53, TARGET_OFFSET, 0x48, 0x83, 0x3a, 0xfe],
        is_direct: true,
    },
];

static MENUS: OnceLock<Menus> = OnceLock::new();
/// Set once a label turned out to be a normal string, so that it is safe to make more of them.
static KNOWS_LABELS: AtomicBool = AtomicBool::new(false);

thread_local! {
    static IS_OURS: Cell<bool> = const { Cell::new(false) };
}

fn guard(what: impl FnOnce() -> Option<()> + std::panic::UnwindSafe) {
    static FAILED: Once = Once::new();
    if catch_unwind(what).is_err() {
        FAILED.call_once(|| files::log("error", "[Loader] Could not add to a menu"));
    }
}

/// Labels and texts of the entries that plugins have for a message.
fn entries_for(message: u64) -> Vec<(String, String)> {
    let entries: Option<Vec<Vec<String>>> = engine::message_menu(message).and_then(|text| {
        let list: serde_json::Value = serde_json::from_str(&text).ok()?;
        list.as_array()?
            .iter()
            .map(|entry| entry.as_array()?.iter().map(|text| Some(text.as_str()?.to_owned())).collect())
            .collect()
    });
    entries
        .into_iter()
        .flatten()
        .filter_map(|entry| <[String; 2]>::try_from(entry).ok())
        .map(|[label, text]| (label, text))
        .collect()
}

/// Adds the submenu to the end of the group with "Copy Message Link".
unsafe fn add_submenu(kinds: *mut Kinds, menus: &Menus, has_entries: impl FnOnce(u64) -> bool) -> Option<()> {
    memory::read(kinds.cast(), size_of::<Kinds>())?;
    let kinds = unsafe { &mut *kinds };
    let length = (kinds.end as usize).checked_sub(kinds.buffer as usize)? / size_of::<Kind>();
    if kinds.next != kinds.buffer
        || length == 0
        || length > kinds.capacity
        || !memory::is_block(kinds.buffer.cast(), kinds.capacity * size_of::<Kind>())
    {
        return None;
    }

    let list = unsafe { std::slice::from_raw_parts(kinds.buffer, length) };
    let has = |kind| list.iter().any(|entry| entry[0] == kind);
    if !has(menus.link) || has(menus.details) {
        return None;
    }

    let context = memory::read(kinds.context.cast(), size_of::<Context>())?;
    let id = usize::from_le_bytes(context.as_chunks::<8>().0[CONTEXT_MESSAGE_ID]) as *const u8;
    let id = u64::from_le_bytes(memory::read(id, 8)?.try_into().ok()?);
    if !has_entries(id) {
        return None;
    }

    let capacity = length + 1;
    let buffer = memory::grow(kinds.buffer.cast(), capacity * size_of::<Kind>())?.cast::<Kind>();
    let mut details = [0; 16];
    details[0] = menus.details;
    unsafe { buffer.add(length).write(details) };
    (kinds.buffer, kinds.next, kinds.capacity, kinds.end) = (buffer, buffer, capacity, unsafe { buffer.add(capacity) });
    Some(())
}

/// Ids of entries have to stay around as long as Phoenix runs.
fn static_id(label: &str) -> &'static str {
    static IDS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let id = format!("vencord-{label}");
    let Ok(mut ids) = IDS.lock() else { return "vencord" };
    if let Some(known) = ids.get(id.as_str()) {
        return known;
    }
    let id: &'static str = id.leak();
    ids.insert(id);
    id
}

unsafe fn add_items(items: *mut RawVec, entries: &[(String, String)], icon: u16) -> Option<()> {
    let items = unsafe { &mut *items };
    let size = size_of::<Item>();
    if entries.is_empty() || items.length > items.capacity {
        return None;
    }

    let total = items.length + entries.len();
    if total > items.capacity {
        let data = if items.capacity == 0 {
            memory::allocate(total * size)?
        } else {
            memory::is_block(items.data, items.capacity * size).then_some(())?;
            memory::grow(items.data, total * size)?
        };
        (items.data, items.capacity) = (data, total);
    }
    for (label, text) in entries {
        let item = Item {
            action: COPY,
            text: RawVec::from_text(text)?,
            label: RawVec::from_text(label)?,
            id: static_id(label),
            icon,
        };
        unsafe { items.data.cast::<Item>().add(items.length).write(item) };
        items.length += 1;
    }
    Some(())
}

unsafe fn rename(label: *mut RawVec) -> Option<()> {
    let label = unsafe { &mut *label };
    let title = RawVec::from_text(TITLE)?;
    memory::free(label.data);
    *label = title;
    Some(())
}

unsafe extern "C-unwind" fn make_entries(output: *mut c_void, kinds: *mut Kinds) -> *mut c_void {
    guard(|| unsafe {
        let has_entries = |id| KNOWS_LABELS.load(Ordering::Relaxed) && !entries_for(id).is_empty();
        add_submenu(kinds, MENUS.get()?, has_entries)
    });
    let original: MakeEntries = unsafe { std::mem::transmute(MAKE_ENTRIES.load(Ordering::Acquire)) };
    unsafe { original(output, kinds) }
}

unsafe extern "C-unwind" fn make_entry(output: *mut c_void, context: *const c_void, kind: *const Kind) -> *mut c_void {
    let original: MakeEntry = unsafe { std::mem::transmute(MAKE_ENTRY.load(Ordering::Acquire)) };
    let details = MENUS.get().filter(|menus| unsafe { (*kind)[0] == menus.details });
    let nothing_clicked = |context: &Context| {
        let target = memory::read(context[CONTEXT_TARGET] as *const u8, 8);
        target.is_some_and(|target| target == (-2_i64).to_le_bytes())
    };

    if let Some(menus) = details
        && let source = if menus.is_direct { context } else { unsafe { *context.cast() } }
        && let Some(bytes) = memory::read(source.cast(), size_of::<Context>())
    {
        let mut copy: Context = [0; 16];
        for (value, bytes) in copy.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *value = usize::from_le_bytes(*bytes);
        }
        if nothing_clicked(&copy) {
            copy[CONTEXT_TARGET] = &raw const NO_TARGET as usize;
            let direct: *const c_void = (&raw const copy).cast();
            let context = if menus.is_direct { direct } else { (&raw const direct).cast() };
            IS_OURS.set(true);
            let result = unsafe { original(output, context, kind) };
            IS_OURS.set(false);
            return result;
        }
    }
    unsafe { original(output, context, kind) }
}

unsafe extern "C-unwind" fn make_items(
    output: *mut RawVec,
    target: *const Target,
    message: u64,
    link: *mut c_void,
    other: *mut c_void,
) -> *mut RawVec {
    let original: MakeItems = unsafe { std::mem::transmute(MAKE_ITEMS.load(Ordering::Acquire)) };
    let result = unsafe { original(output, target, message, link, other) };
    guard(|| unsafe {
        KNOWS_LABELS.load(Ordering::Relaxed).then_some(())?;
        add_items(output, &entries_for(message), MENUS.get()?.icon)
    });
    result
}

unsafe extern "C-unwind" fn make_label(output: *mut RawVec, kind: *const Kind) -> *mut RawVec {
    let original: MakeLabel = unsafe { std::mem::transmute(MAKE_LABEL.load(Ordering::Acquire)) };
    let result = unsafe { original(output, kind) };
    guard(|| unsafe {
        let label = &*output;
        if label.length == 0 || label.length > label.capacity || !memory::is_block(label.data, label.capacity) {
            return None;
        }
        KNOWS_LABELS.store(true, Ordering::Relaxed);
        if IS_OURS.get() { rename(output) } else { None }
    });
    result
}

/// Where a `match` on a kind continues for each kind, from the table that it is compiled to.
fn branches(program: &Program, function: usize, load_kind: &[u8]) -> Option<BTreeMap<u8, usize>> {
    let start = program.code(function, 128)?;
    // `lea rcx, [table]`, which comes right after loading the kind
    let load = memmem::find(start, load_kind)? + load_kind.len();
    (start.get(load..load + 3)? == [0x48, 0x8d, 0x0d]).then_some(())?;
    let distance = i32::from_le_bytes(start.get(load + 3..load + 7)?.try_into().ok()?);
    let table = (function + load + 7).checked_add_signed(distance as isize)?;

    let targets = (0..64).map_while(|kind: u8| {
        let entry = program.constant(table + usize::from(kind) * 4, 4)?;
        let target = table.checked_add_signed(i32::from_le_bytes(entry.try_into().ok()?) as isize)?;
        (function..function + 0x2000).contains(&target).then_some((kind, target))
    });
    Some(targets.collect())
}

/// The icon of "Copy Message ID", if this is the function that makes the submenu's list with items like `Item`.
fn copy_icon(program: &Program, function: usize) -> Option<u16> {
    // Space for two items, and the icon of the second
    let code = program.code(function, 0x500)?;
    memmem::find(code, &[0xb9, 160, 0, 0, 0, 0xba, 8, 0, 0, 0])?;
    // mov rax, 1 << 63; xor rax, [target]; cmp rax, 1, which is where it leaves the list empty for `NO_TARGET`
    memmem::find(code, &[0x48, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0x80, 0x48, 0x33, 0x02, 0x48, 0x83, 0xf8, 0x01])?;
    let set_icon = [0x66, 0xc7, 0x82, 80 + std::mem::offset_of!(Item, icon) as u8, 0, 0, 0];
    let icon = memmem::find(code, &set_icon)? + set_icon.len();
    Some(u16::from_le_bytes(code.get(icon..icon + 2)?.try_into().ok()?))
}

pub fn find(program: &Path) -> Result<Menus, String> {
    let program = Program::open(program)?;
    let single = |functions: BTreeSet<usize>, what: &str| match functions.first() {
        Some(&function) if functions.len() == 1 => Ok(function),
        _ => Err(format!("found {} functions that make {what} instead of one", functions.len())),
    };

    let mut lists = program.functions_using("copy-message-id")?;
    lists.retain(|&function| copy_icon(&program, function).is_some());
    let make_items = single(lists, "the list of a submenu")?;
    // Every entry reads its kind through the third argument, and labels through the second
    const LOADS_KIND: [u8; 4] = [0x41, 0x0f, 0xb6, 0x00];
    let mut make_entry = single(program.callers(make_items)?, "menu entries")?;
    if branches(&program, make_entry, &LOADS_KIND).is_none() {
        // The submenu has a function of its own
        make_entry = single(program.callers(make_entry)?, "menu entries")?;
    }

    // Phoenix makes the first entry of a group in one function, and the others in one that it calls
    let mut groups = program.callers(make_entry)?;
    for function in groups.clone() {
        if program.callers(function)?.is_subset(&groups) {
            groups.remove(&function);
        }
    }
    let make_entries = single(groups, "menu groups")?;

    let mut labels = program.functions_using("SPEAK_MESSAGE")?;
    let others = program.functions_using("COPY_ID_MESSAGE")?;
    labels.retain(|function| others.contains(function));
    let make_label = single(labels, "labels of menu entries")?;
    if !program.callers(make_label)?.contains(&make_entry) {
        return Err("menu entries get their labels in an unknown way".into());
    }

    let unknown = |what: &str| format!("{what} of the message menu has changed");
    let entries = branches(&program, make_entry, &LOADS_KIND).ok_or_else(|| unknown("the structure"))?;
    let labels = branches(&program, make_label, &[0x0f, 0xb6, 0x02]).ok_or_else(|| unknown("the labels"))?;

    let start = program.code(make_entry, 128).unwrap_or_default();
    let layout = LAYOUTS.iter().find(|layout| memmem::find(start, layout.keeps_context).is_some());
    let layout = layout.ok_or_else(|| unknown("the context"))?;
    let kind_with = |branches: &BTreeMap<u8, usize>, is_wanted: &dyn Fn(usize) -> bool| {
        let mut kinds = branches.iter().filter(|&(_, &target)| is_wanted(target)).map(|(&kind, _)| kind);
        kinds.next().filter(|_| kinds.next().is_none())
    };
    let details = kind_with(&entries, &|target| program.code(target, 8) == Some(&layout.loads_target));
    let link = kind_with(&labels, &|target| {
        let text = || {
            let code = program.code(target, 7)?.strip_prefix(&[0x48, 0x8d, 0x05])?;
            let text = (target + 7).checked_add_signed(i32::from_le_bytes(code.try_into().ok()?) as isize)?;
            program.constant(text, 17)
        };
        text() == Some(b"Copy Message Link")
    });

    Ok(Menus {
        make_entries,
        make_entry,
        make_items,
        make_label,
        link: link.ok_or_else(|| unknown("the link entry"))?,
        details: details.ok_or_else(|| unknown("the submenu entry"))?,
        icon: copy_icon(&program, make_items).ok_or_else(|| unknown("an item"))?,
        is_direct: layout.is_direct,
    })
}

pub fn install(menus: Menus) -> Result<(), String> {
    MENUS.set(menus.clone()).map_err(|_| "menus were hooked twice".to_owned())?;
    // The submenu is added by the last one, when the others are ready for it
    memory::hook(menus.make_label, make_label as *mut c_void, &MAKE_LABEL)?;
    memory::hook(menus.make_items, make_items as *mut c_void, &MAKE_ITEMS)?;
    memory::hook(menus.make_entry, make_entry as *mut c_void, &MAKE_ENTRY)?;
    memory::hook(menus.make_entries, make_entries as *mut c_void, &MAKE_ENTRIES)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENUS: Menus = Menus {
        make_entries: 0,
        make_entry: 0,
        make_items: 0,
        make_label: 0,
        link: 17,
        details: 29,
        icon: 5,
        is_direct: false,
    };

    fn kind(number: u8) -> Kind {
        let mut kind = [7; 16];
        kind[0] = number;
        kind
    }

    /// Runs `add_submenu` on a vector and returns what is in it afterwards.
    fn with_submenu(list: Vec<Kind>, has_entries: bool) -> Vec<u8> {
        let message = 123_u64;
        let mut context: Context = [0; 16];
        context[CONTEXT_MESSAGE_ID] = &raw const message as usize;

        let mut list = std::mem::ManuallyDrop::new(list);
        let buffer = list.as_mut_ptr();
        let end = unsafe { buffer.add(list.len()) };
        let mut kinds = Kinds { buffer, next: buffer, capacity: list.capacity(), end, context: &context };
        unsafe {
            add_submenu(&mut kinds, &MENUS, |id| {
                assert_eq!(id, message);
                has_entries
            });
            let length = kinds.end.offset_from_unsigned(kinds.next);
            // Freeing it with Rust's allocator checks that the vector is still valid
            Vec::from_raw_parts(kinds.buffer, length, kinds.capacity).iter().map(|kind| kind[0]).collect()
        }
    }

    #[test]
    fn adds_the_submenu_once() {
        assert_eq!(with_submenu(vec![kind(15), kind(17)], true), [15, 17, 29]);
        assert_eq!(with_submenu(vec![kind(15), kind(17)], false), [15, 17]);
        assert_eq!(with_submenu(vec![kind(15), kind(6)], true), [15, 6]);
        assert_eq!(with_submenu(vec![kind(17), kind(29)], true), [17, 29]);
        assert!(with_submenu(Vec::new(), true).is_empty());

        let mut roomy = Vec::with_capacity(40);
        roomy.push(kind(17));
        assert_eq!(with_submenu(roomy, true), [17, 29]);
    }

    #[test]
    fn adds_items() {
        let entries = [("Copy é".to_owned(), "x".repeat(5000)), ("Copy".to_owned(), String::new())];
        let mut items = RawVec { capacity: 0, data: 8 as *mut u8, length: 0 };
        unsafe {
            assert!(add_items(&mut items, &[], 5).is_none());
            add_items(&mut items, &entries, 5).unwrap();
            add_items(&mut items, &entries, 5).unwrap();

            let items = Vec::from_raw_parts(items.data.cast::<Item>(), items.length, items.capacity);
            assert_eq!(items.len(), 4);
            for (item, (label, text)) in items.iter().zip(entries.iter().cycle()) {
                let own = |raw: &RawVec| String::from_raw_parts(raw.data, raw.length, raw.capacity);
                assert_eq!((own(&item.label), own(&item.text)), (label.clone(), text.clone()));
                assert_eq!((item.action, item.id, item.icon), (COPY, format!("vencord-{label}").as_str(), 5));
            }
            assert!(std::ptr::eq(items[0].id, items[2].id));
        }
    }

    #[test]
    fn renames_labels() {
        let mut label = RawVec::from_text("Message Details").unwrap();
        unsafe {
            rename(&mut label).unwrap();
            assert_eq!(String::from_raw_parts(label.data, label.length, label.capacity), TITLE);
        }
    }
}
