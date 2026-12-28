/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Hooks functions that stand in for Discord's, with the same arguments and the same ownership of memory. They use all of
//! their arguments, because the compiler doesn't pass them otherwise.

use std::{env, fs, hint::black_box, slice, str};

use iced_x86::{Decoder, DecoderOptions};

use super::*;

thread_local! {
    static STAFF: Cell<bool> = const { Cell::new(false) };
    static OPEN_PAGE: Cell<u32> = const { Cell::new(0) };
    static SEARCHING: Cell<bool> = const { Cell::new(false) };
    static NOTIFIED: Cell<usize> = const { Cell::new(0) };
    static RECEIVED: Cell<usize> = const { Cell::new(0) };
    static ELEMENTS: Cell<isize> = const { Cell::new(0) };
}

struct Element {
    title: String,
    description: String,
    is_on: bool,
    is_disabled: bool,
    received: Received,
}

const STAFF_PAGES: [u8; 3] = [22, 23, 24];
static CATEGORY: [u32; 4] = [1, 0, 0, 0];
static DISCORD_TABLE: MessageTable =
    MessageTable { drop: drop_message, size: 24, align: 8, type_id: discord_message_type };

extern "C" fn discord_message_type(out: *mut [u64; 2]) -> *mut [u64; 2] {
    unsafe { out.write([1, 2]) };
    out
}

unsafe fn read(text: &Text) -> String {
    assert_eq!(text.kind as u8, 0x18);
    unsafe { str::from_utf8(slice::from_raw_parts(text.data, text.length)) }.unwrap().to_owned()
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_label(out: *mut Text, number: u8) -> *mut Text {
    unsafe { out.write(Text::new(if black_box(number) == 17 { "Developer" } else { "Phoenix Dev" })) };
    out
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_filter(out: *mut RawVec, unused1: *mut [usize; 4]) -> *mut RawVec {
    black_box((unused1,));
    let mut list = RawVec { capacity: 0, data: std::ptr::dangling_mut(), length: 0 };
    if black_box(STAFF.get()) {
        list = RawVec { capacity: 8, data: allocate(8).unwrap(), length: 1 };
        unsafe { list.data.write(22) };
    }
    unsafe { out.write(list) };
    out
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_header(out: *mut Header, category: *const u32) -> *mut Header {
    unsafe { out.write(Header { level: *black_box(category), title: Text::new("Staff Only") }) };
    out
}

#[inline(never)]
extern "C" fn fake_view(unused1: Pointer, number: u32, unused2: Pointer, unused3: Pointer) -> usize {
    black_box((unused1, unused2, unused3));
    black_box(number as usize) + 1000
}

#[inline(never)]
extern "C" fn fake_open_view(app: Pointer) -> usize {
    black_box(fake_view(null_mut(), black_box(OPEN_PAGE.get()), null_mut(), app))
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_row(
    id: *mut RowId,
    title: *mut RowTitle,
    a: u16,
    b: usize,
    details: *mut RowDetails,
    is_on: u8,
    is_disabled: u8,
    theme: Pointer,
) -> Pointer {
    unsafe {
        assert_eq!((a, b, (*id).kind, (*details).first, theme as usize), (0xffff, 0, 0, 7, 8));
        assert_eq!((*title).label.kind as u8, 0xff);
        let message = allocate(40).unwrap().cast::<Message>();
        (*message).strong = Cell::new(1);
        let element = fake_switch(
            title.cast(),
            (&raw mut (*details).description).cast(),
            null_mut(),
            is_on,
            is_disabled,
            message,
            &DISCORD_TABLE,
            theme,
        );
        black_box(element)
    }
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_switch(
    title: Pointer,
    description: Pointer,
    unused1: Pointer,
    is_on: u8,
    is_disabled: u8,
    message: *const Message,
    table: *const MessageTable,
    unused2: Pointer,
) -> Pointer {
    black_box((unused1, unused2));
    ELEMENTS.set(ELEMENTS.get() + 1);
    let (title, description) = unsafe { (read(&*title.cast()), read(&*description.cast())) };
    let received = Received { message, table };
    Box::into_raw(Box::new(Element { title, description, is_on: is_on != 0, is_disabled: is_disabled != 0, received }))
        .cast()
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_wrap(
    context: Pointer,
    unused1: *const u8,
    unused2: usize,
    mut element: Pointer,
    a: Pointer,
    b: Pointer,
) -> Pointer {
    black_box((unused1, unused2));
    assert_eq!((context as usize, a as usize, b as usize), (4, 5, 6));
    if black_box(SEARCHING.get()) {
        unsafe { fake_drop(&mut element) };
        return null_mut();
    }
    element
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_drop(element: *mut Pointer) {
    ELEMENTS.set(ELEMENTS.get() - 1);
    let element = unsafe { Box::from_raw((*element).cast::<Element>()) };
    if std::ptr::eq(element.received.table, &DISCORD_TABLE) {
        free(element.received.message.cast_mut().cast());
    }
}

/// Moves the list into the element, which here is the list itself.
#[inline(never)]
unsafe extern "C-unwind" fn fake_children(element: Pointer, list: *mut RawVec) -> Pointer {
    let list = unsafe { std::ptr::read(black_box(list)) };
    unsafe { element.cast::<RawVec>().write(list) };
    element
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_build(
    unused1: Pointer,
    unused2: *const ViewContext,
    unused3: Pointer,
    unused4: Pointer,
) -> Pointer {
    black_box((unused1, unused2, unused3, unused4));
    let mut list = RawVec { capacity: 2, data: allocate(16).unwrap(), length: 0 };
    let mut id = RowId { data: MODEL.as_ptr(), length: MODEL.len(), kind: 0, unused: 0 };
    let mut title = RowTitle { title: Text::new("Developer Mode"), label: Text::NONE };
    let mut details = RowDetails { first: 7, description: Text::new("Shows IDs") };
    unsafe {
        let element = fake_row(&mut id, &mut title, 0xffff, 0, &mut details, 0, 0, 8 as Pointer);
        let element = fake_wrap(4 as Pointer, MODEL_ID.as_ptr(), MODEL_ID.len(), element, 5 as Pointer, 6 as Pointer);
        if !element.is_null() {
            list.data.cast::<Pointer>().write(element);
            list.length = 1;
        }
        let out = Box::into_raw(Box::new(RawVec { capacity: 0, data: null_mut(), length: 0 }));
        black_box(fake_children(out.cast(), &mut list))
    }
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_receive(
    unused1: Pointer,
    received: *const Received,
    unused2: Pointer,
    unused3: Pointer,
) {
    black_box((unused1, unused2, unused3));
    assert!(std::ptr::eq(unsafe { (*received).table }, &DISCORD_TABLE));
    RECEIVED.set(black_box(RECEIVED.get()) + 1);
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_notify(app: Pointer, id: u32, generation: u32) {
    assert_eq!((app as usize, id, generation), (9, 10, 11));
    NOTIFIED.set(black_box(NOTIFIED.get()) + 1);
}

/// Where `caller` continues after it called `function`.
fn return_address(caller: Pointer, function: Pointer) -> Pointer {
    let code = unsafe { slice::from_raw_parts(caller as *const u8, 1024) };
    let mut decoder = Decoder::with_ip(64, code, caller as u64, DecoderOptions::NONE);
    let call = decoder.iter().find(|i| i.is_call_near() && i.near_branch_target() == function as u64);
    call.unwrap().next_ip() as Pointer
}

fn open(number: u32) -> usize {
    OPEN_PAGE.set(number);
    fake_open_view(9 as Pointer)
}

/// Draws the Developer page and passes what is on it to `check`, before Discord would free it.
fn draw<T>(check: impl FnOnce(&[&Element]) -> T) -> T {
    let context = ViewContext { app: 9 as Pointer, id: 10, generation: 11 };
    unsafe {
        let list = Box::from_raw(fake_build(null_mut(), &context, null_mut(), null_mut()).cast::<RawVec>());
        assert!(list.length <= list.capacity && is_block(list.data, list.capacity * 8));
        let pointers = slice::from_raw_parts_mut(list.data.cast::<Pointer>(), list.length);
        let elements: Vec<&Element> = pointers.iter().map(|element| &*element.cast::<Element>()).collect();
        let result = check(&elements);
        drop(elements);
        for element in pointers {
            fake_drop(element);
        }
        free(list.data);
        assert_eq!(ELEMENTS.get(), 0, "every row is freed once");
        result
    }
}

fn click(title: &str) {
    draw(|rows| {
        let row = rows.iter().find(|row| row.title == title).unwrap();
        unsafe { fake_receive(null_mut(), &row.received, null_mut(), 9 as Pointer) };
    });
}

fn titles() -> Vec<(String, bool)> {
    draw(|rows| rows.iter().map(|row| (row.title.clone(), row.is_on)).collect())
}

fn sidebar_pages() -> Vec<u8> {
    let pages = STAFF_PAGES.as_ptr() as usize;
    let mut list = RawVec { capacity: 0, data: null_mut(), length: 0 };
    unsafe {
        fake_filter(&mut list, &mut [pages, pages + 3, 0, 0]);
        let result = slice::from_raw_parts(list.data, list.length).to_vec();
        if list.capacity != 0 {
            free(list.data);
        }
        result
    }
}

fn category_title() -> String {
    let mut out = Header { level: 0, title: Text::NONE };
    unsafe { read(&(*fake_header(&mut out, CATEGORY.as_ptr())).title) }
}

fn page_title(number: u8) -> String {
    let mut out = Text::NONE;
    unsafe { read(&*fake_label(&mut out, number)) }
}

const PLUGINS: &str = r#"[
    { "name": "First", "description": "Does things", "default": false, "required": false, "settings": [
        { "key": "First_a", "title": "A", "description": "About A", "type": "switch", "default": true },
        { "key": "First_b", "title": "B", "description": "About B", "type": "text", "default": "" }
    ] },
    { "name": "Second", "description": "Is always there.", "default": true, "required": true, "settings": [] },
    { "name": "Third", "description": "Is on", "default": true, "required": false, "settings": [] }
]"#;

#[test]
fn adds_a_page() {
    let folder = env::temp_dir().join(format!("vencord-page-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("plugins.json"), PLUGINS).unwrap();
    fs::write(folder.join("settings.json"), r#"{ "Other": 5 }"#).unwrap();
    // Nothing else in the tests of this library uses the settings
    unsafe { env::set_var("VENCORD_USER_DATA_DIR", &folder) };

    let base = unsafe { GetModuleHandleW(null()) } as usize;
    let offset = |address: Pointer| address as usize - base;
    let found = Found {
        label: offset(fake_label as Pointer),
        filter: offset(fake_filter as Pointer),
        header: offset(fake_header as Pointer),
        category: offset(CATEGORY.as_ptr() as Pointer),
        category_pages: offset(STAFF_PAGES.as_ptr() as Pointer),
        view: offset(fake_view as Pointer),
        open_view: offset(return_address(fake_open_view as Pointer, fake_view as Pointer)),
        build: offset(fake_build as Pointer),
        row: offset(fake_row as Pointer),
        switch: offset(fake_switch as Pointer),
        wrap: offset(fake_wrap as Pointer),
        children: offset(fake_children as Pointer),
        after_children: offset(return_address(fake_build as Pointer, fake_children as Pointer)),
        drop_element: offset(fake_drop as Pointer),
        receive: offset(fake_receive as Pointer),
        notify: offset(fake_notify as Pointer),
    };
    assert_eq!((sidebar_pages(), titles().len()), (vec![], 1));
    install(found, &folder).unwrap();

    // Staff keep their own page
    STAFF.set(true);
    assert_eq!(sidebar_pages(), [22]);
    assert_eq!((category_title().as_str(), page_title(25).as_str(), open(25)), ("Staff Only", "Phoenix Dev", 1025));
    STAFF.set(false);

    assert_eq!(sidebar_pages(), [25]);
    assert_eq!((category_title().as_str(), page_title(25).as_str()), ("Vencord", "Plugins"));
    assert_eq!(page_title(17), "Developer");

    // The real Developer page stays the same, and its switches still reach Discord
    assert_eq!(open(17), 1017);
    assert_eq!(titles(), [("Developer Mode".to_owned(), false)]);
    click("Developer Mode");
    assert_eq!((RECEIVED.get(), NOTIFIED.get()), (1, 0));

    assert_eq!((open(25), NOTIFIED.get()), (1017, 1));
    let rows = |rows: &[(&str, bool)]| -> Vec<(String, bool)> {
        rows.iter().map(|(title, is_on)| ((*title).to_owned(), *is_on)).collect()
    };
    assert_eq!(titles(), rows(&[("First", false), ("Second", true), ("Third", true)]));
    draw(|rows| {
        assert_eq!(rows[0].description, "Does things. The Vencord settings window has more options.");
        assert_eq!([rows[0].is_disabled, rows[1].is_disabled], [false, true]);
    });

    click("First");
    assert_eq!(titles(), rows(&[("First", true), ("First: A", true), ("Second", true), ("Third", true)]));
    click("First: A");
    click("Third");
    assert_eq!(titles(), rows(&[("First", true), ("First: A", false), ("Second", true), ("Third", false)]));
    assert_eq!((RECEIVED.get(), NOTIFIED.get()), (1, 4));
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(folder.join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved, serde_json::json!({ "Other": 5, "First": true, "First_a": false, "Third": false }));

    SEARCHING.set(true);
    assert_eq!(titles(), []);
    SEARCHING.set(false);

    assert_eq!((open(17), NOTIFIED.get()), (1017, 5));
    assert_eq!(titles(), [("Developer Mode".to_owned(), false)]);
    fs::remove_dir_all(folder).unwrap();
}
