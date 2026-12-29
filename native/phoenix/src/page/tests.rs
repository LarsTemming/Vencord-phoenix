/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Hooks functions that stand in for Discord's, with the same arguments and the same ownership of memory. They use all of
//! their arguments, because the compiler doesn't pass them otherwise.

use std::{cell::RefCell, env, fs, hint::black_box, slice, str};

use iced_x86::{Decoder, DecoderOptions};

use super::{cards::*, find_cards::Cards, *};
use crate::shared::DATA_DIR;

thread_local! {
    static STAFF: Cell<bool> = const { Cell::new(false) };
    static PAGES: RefCell<Vec<ListedPage>> = const { RefCell::new(Vec::new()) };
    static OPEN_VIEW: Cell<ViewId> = const { Cell::new(ViewId { number: 10, generation: 1 }) };
    static SEARCHING: Cell<bool> = const { Cell::new(false) };
    static NOTIFIED: Cell<usize> = const { Cell::new(0) };
    static RECEIVED: Cell<usize> = const { Cell::new(0) };
    static ELEMENTS: Cell<isize> = const { Cell::new(0) };
    /// Extra elements that were made for a row, but don't belong to one yet
    static EXTRAS: RefCell<Vec<Pointer>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Row,
    Box,
    Search,
    Text,
}

struct Element {
    part: Part,
    title: String,
    description: String,
    is_on: bool,
    is_disabled: bool,
    received: Option<Received>,
    list: RawVec,
    /// Padding at the sides and above, and the size of the corners
    sizes: [f32; 3],
    color: u32,
}

impl Element {
    fn make(part: Part, title: String) -> Self {
        ELEMENTS.set(ELEMENTS.get() + 1);
        Self {
            part,
            title,
            description: String::new(),
            is_on: false,
            is_disabled: false,
            received: None,
            list: RawVec { capacity: 0, data: null_mut(), length: 0 },
            sizes: [0.0; 3],
            color: 0,
        }
    }

    fn give(self) -> Pointer {
        Box::into_raw(Box::new(self)).cast()
    }

    fn children(&self) -> Vec<&Element> {
        if self.list.length == 0 {
            return Vec::new();
        }
        let list = unsafe { slice::from_raw_parts(self.list.data.cast::<*const Element>(), self.list.length) };
        list.iter().map(|&element| unsafe { &*element }).collect()
    }
}

/// The page's number, and the closure that opens it
type ListedPage = (u8, *const Cell<usize>, *const OpenTable);

const STAFF_PAGES: [u8; 3] = [22, 23, 24];
static CATEGORY: [u32; 4] = [1, 0, 0, 0];
static DISCORD_TABLE: MessageTable =
    MessageTable { drop: drop_message, size: 24, align: 8, type_id: discord_message_type };
static SEARCH_TABLE: MessageTable = MessageTable { size: 80, ..DISCORD_TABLE };
const SEARCH_KIND: u64 = 0x8000_0000_0000_005c;
static COLORS: [u32; 4] = [1, 2, 0x1234_56ff, 3];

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

/// Returns the closure that it replaces, if there is one.
#[inline(never)]
unsafe extern "C-unwind" fn fake_insert(
    list: Pointer,
    number: u32,
    closure: *const Cell<usize>,
    table: *const OpenTable,
) -> Pointer {
    assert_eq!(list as usize, 3);
    PAGES.with_borrow_mut(|pages| pages.push((black_box(number) as u8, closure, table)));
    null_mut()
}

/// Makes a new view, like Discord does each time.
#[inline(never)]
unsafe extern "C-unwind" fn fake_open_developer(out: Pointer, closure: Pointer, app: Pointer, d: Pointer) -> Pointer {
    black_box((closure, d));
    assert_eq!(app as usize, 9);
    let number = OPEN_VIEW.get().number + 1;
    OPEN_VIEW.set(ViewId { number, generation: 1 });
    unsafe { out.byte_add(OPENED_VIEW).cast::<ViewId>().write(OPEN_VIEW.get()) };
    out
}

static DEVELOPER_TABLE: OpenTable =
    OpenTable { drop: 1, size: 144, align: 8, call_once: 2, call_mut: 3, call: fake_open_developer };
static OTHER_TABLE: OpenTable = OpenTable { size: 72, ..DEVELOPER_TABLE };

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
        assert_eq!((a, b, (*id).kind, theme as usize), (0xffff, 0, 0, COLORS.as_ptr() as usize));
        let mut extra = (*details).extra;
        let mut visible = String::new();
        if !extra.is_null() {
            let owned =
                EXTRAS.with_borrow_mut(|extras| extras.iter().position(|&e| e == extra).map(|i| extras.remove(i)));
            assert!(owned.is_some(), "an extra element belongs to one row");
            visible.clone_from(&(*extra.cast::<Element>()).title);
            fake_drop(&mut extra);
        }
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
        // Discord only shows the element. The other text is for screen readers.
        assert_eq!((*element.cast::<Element>()).description, visible);
        black_box(element)
    }
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_description(
    style: u16,
    color: u32,
    unused: u32,
    text: *mut Text,
    theme: Pointer,
) -> Pointer {
    black_box(unused);
    assert_eq!((style, color, theme as usize), (15, 2, COLORS.as_ptr() as usize));
    let element = Element::make(Part::Text, unsafe { read(&*text) }).give();
    EXTRAS.with_borrow_mut(|extras| extras.push(element));
    element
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
    let (title, description) = unsafe { (read(&*title.cast()), read(&*description.cast())) };
    let received = Some(Received { message, table });
    let row = Element::make(Part::Row, title);
    Element { description, is_on: is_on != 0, is_disabled: is_disabled != 0, received, ..row }.give()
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
    if let Some(received) = &element.received
        && std::ptr::eq(received.table, &DISCORD_TABLE)
    {
        free(received.message.cast_mut().cast());
    }
    if element.list.capacity != 0 {
        let list = &element.list;
        assert!(list.length <= list.capacity && is_block(list.data, list.capacity * 8));
        for index in 0..list.length {
            unsafe { fake_drop(list.data.cast::<Pointer>().add(index)) };
        }
        free(list.data);
    }
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_element() -> Pointer {
    Element::make(black_box(Part::Box), String::new()).give()
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_space(steps: u8) -> f32 {
    f32::from(black_box(steps)) * 2.0
}

#[inline(never)]
unsafe extern "C-unwind" fn fake_corner_size(size: u8) -> f32 {
    f32::from(black_box(size)) * 100.0
}

unsafe extern "C-unwind" fn fake_style<const INDEX: usize>(element: Pointer, size: f32) -> Pointer {
    unsafe { (*element.cast::<Element>()).sizes[INDEX] = size };
    element
}

unsafe extern "C-unwind" fn fake_background(element: Pointer, color: u32) -> Pointer {
    unsafe { (*element.cast::<Element>()).color = color };
    element
}

unsafe extern "C-unwind" fn fake_text(text: *mut Text, other: *mut Text, style: u8, theme: Pointer) -> Pointer {
    assert_eq!((unsafe { (*other).kind } as u8, style, theme as usize), (0xff, 3, COLORS.as_ptr() as usize));
    Element::make(Part::Text, unsafe { read(&*text) }).give()
}

#[repr(C)]
struct FakeSearchBox {
    id: Text,
    value: RawVec,
    kind: u64,
}

unsafe extern "C-unwind" fn fake_search_box(
    out: *mut FakeSearchBox,
    id: *const u8,
    length: usize,
    value: *mut RawVec,
) -> *mut FakeSearchBox {
    unsafe { out.write(FakeSearchBox { id: Text { kind: 0x18, data: id, length }, value: value.read(), kind: 0 }) };
    out
}

unsafe extern "C-unwind" fn fake_on_clear(
    out: *mut FakeSearchBox,
    old: *mut FakeSearchBox,
    message: *mut SearchMessage,
) -> *mut FakeSearchBox {
    unsafe {
        assert_eq!(((*message).text.capacity, (*message).text.length), (0, 0));
        out.write(FakeSearchBox { kind: (*message).kind, ..old.read() });
    }
    out
}

unsafe extern "C-unwind" fn fake_finish(search_box: *mut FakeSearchBox, theme: Pointer) -> Pointer {
    assert_eq!(theme as usize, COLORS.as_ptr() as usize);
    unsafe {
        let FakeSearchBox { id, value, kind } = search_box.read();
        assert_eq!((read(&id).as_str(), kind), ("Vencord_search", SEARCH_KIND));
        let text = slice::from_raw_parts(value.data, value.length).to_vec();
        if value.capacity != 0 {
            free(value.data);
        }
        Element::make(Part::Search, String::from_utf8(text).unwrap()).give()
    }
}

/// Moves the list into the element.
#[inline(never)]
unsafe extern "C-unwind" fn fake_children(element: Pointer, list: *mut RawVec) -> Pointer {
    let list = unsafe { std::ptr::read(black_box(list)) };
    unsafe { (*element.cast::<Element>()).list = list };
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
    let theme = COLORS.as_ptr().cast_mut().cast();
    let extra = unsafe { fake_description(15, 2, 0, &mut Text::new("Shows IDs"), theme) };
    let mut details = RowDetails { extra, description: Text::new("Shows IDs") };
    unsafe {
        let element = fake_row(&mut id, &mut title, 0xffff, 0, &mut details, 0, 0, COLORS.as_ptr().cast_mut().cast());
        let element = fake_wrap(4 as Pointer, MODEL_ID.as_ptr(), MODEL_ID.len(), element, 5 as Pointer, 6 as Pointer);
        if !element.is_null() {
            list.data.cast::<Pointer>().write(element);
            list.length = 1;
        }
        let out = Element::make(Part::Box, "rows".to_owned()).give();
        black_box(fake_children(out, &mut list))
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
    assert_eq!((app as usize, ViewId { number: id, generation }), (9, OPEN_VIEW.get()));
    NOTIFIED.set(black_box(NOTIFIED.get()) + 1);
}

/// Where `caller` continues after it called `function`.
fn return_address(caller: Pointer, function: Pointer) -> Pointer {
    let code = unsafe { slice::from_raw_parts(caller as *const u8, 1024) };
    let mut decoder = Decoder::with_ip(64, code, caller as u64, DecoderOptions::NONE);
    let call = decoder.iter().find(|i| i.is_call_near() && i.near_branch_target() == function as u64);
    call.unwrap().next_ip() as Pointer
}

/// Makes the list of pages, and returns their numbers and how many owners the Developer page's closure has.
fn open_settings() -> (Vec<u8>, usize) {
    PAGES.with_borrow_mut(Vec::clear);
    let closures: &[Cell<usize>; 2] = Box::leak(Box::new([Cell::new(1), Cell::new(1)]));
    unsafe {
        fake_insert(3 as Pointer, 16, &closures[0], &OTHER_TABLE);
        fake_insert(3 as Pointer, 17, &closures[1], &DEVELOPER_TABLE);
    }
    assert_eq!(closures[0].get(), 1);
    let mut numbers: Vec<u8> = PAGES.with_borrow(|pages| pages.iter().map(|page| page.0).collect());
    numbers.sort_unstable();
    (numbers, closures[1].get())
}

/// Opens a page if it is in the list. Discord shows nothing for the others.
fn open(number: u8) -> bool {
    let Some((_, closure, table)) = PAGES.with_borrow(|pages| pages.iter().find(|page| page.0 == number).copied())
    else {
        return false;
    };
    let mut out = [0_u64; 8];
    unsafe {
        assert_eq!(((*table).drop, (*table).size, (*table).align), (1, 144, 8));
        ((*table).call)(out.as_mut_ptr().cast(), closure.cast_mut().cast(), 9 as Pointer, null_mut());
    }
    true
}

/// Draws the Developer page and passes what is on it to `check`, before Discord would free it.
fn draw<T>(check: impl FnOnce(&[&Element]) -> T) -> T {
    let context = ViewContext { app: 9 as Pointer, view: OPEN_VIEW.get() };
    unsafe {
        let mut page = fake_build(null_mut(), &context, null_mut(), null_mut());
        let result = check(&(*page.cast::<Element>()).children());
        fake_drop(&mut page);
        assert_eq!(ELEMENTS.get(), 0, "everything is freed once");
        assert!(EXTRAS.with_borrow(Vec::is_empty), "every description is in a row");
        result
    }
}

/// Like `draw`, but with only the rows, also those in cards.
fn draw_rows<T>(check: impl FnOnce(&[&Element]) -> T) -> T {
    draw(|elements| {
        let rows = elements.iter().flat_map(|&element| match element.part {
            Part::Box => element.children(),
            _ => vec![element],
        });
        check(&rows.filter(|element| element.part == Part::Row).collect::<Vec<_>>())
    })
}

/// What the page has from top to bottom, and how many rows are in each card.
fn parts() -> Vec<(Part, usize)> {
    draw(|elements| elements.iter().map(|element| (element.part, element.children().len())).collect())
}

/// Sends what the search box sends, which keeps the message.
fn search(text: &str) {
    let text = RawVec::from_text(text).unwrap();
    let message = SearchMessage { kind: SEARCH_KIND, text, unused: [0; 6] };
    let shared = SharedMessage { owners: [1, 1], message };
    let received = Received { message: (&raw const shared).cast(), table: &SEARCH_TABLE };
    unsafe { fake_receive(null_mut(), &received, null_mut(), 9 as Pointer) };
    if shared.message.text.capacity != 0 {
        free(shared.message.text.data);
    }
}

fn click(title: &str) {
    draw_rows(|rows| {
        let row = rows.iter().find(|row| row.title == title).unwrap();
        unsafe { fake_receive(null_mut(), row.received.as_ref().unwrap(), null_mut(), 9 as Pointer) };
    });
}

fn titles() -> Vec<(String, bool)> {
    draw_rows(|rows| rows.iter().map(|row| (row.title.clone(), row.is_on)).collect())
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
    { "name": "First", "description": "Does things", "help": "Does many things", "default": false, "required": false, "settings": [
        { "key": "First_a", "title": "A", "description": "About A", "type": "switch", "default": true },
        { "key": "First_b", "title": "B", "description": "About B", "type": "text", "default": "" }
    ] },
    { "name": "Second", "help": "Is always there.", "default": true, "required": true, "settings": [] },
    { "name": "Third", "description": "Is on", "default": true, "required": false, "settings": [] }
]"#;

#[test]
fn adds_a_page() {
    let _alone = crate::found::tests::alone();
    let folder = &*DATA_DIR;
    assert!(folder.starts_with(env::temp_dir()));
    fs::write(folder.join("plugins.json"), PLUGINS).unwrap();
    fs::write(folder.join("settings.json"), r#"{ "Other": 5 }"#).unwrap();

    let base = unsafe { GetModuleHandleW(null()) } as usize;
    let offset = |address: Pointer| address as usize - base;
    let found = Found {
        label: offset(fake_label as Pointer),
        filter: offset(fake_filter as Pointer),
        header: offset(fake_header as Pointer),
        category: offset(CATEGORY.as_ptr() as Pointer),
        category_pages: offset(STAFF_PAGES.as_ptr() as Pointer),
        insert: offset(fake_insert as Pointer),
        open_table: offset((&raw const DEVELOPER_TABLE).cast_mut().cast()),
        build: offset(fake_build as Pointer),
        row: offset(fake_row as Pointer),
        switch: offset(fake_switch as Pointer),
        wrap: offset(fake_wrap as Pointer),
        children: offset(fake_children as Pointer),
        after_children: offset(return_address(fake_build as Pointer, fake_children as Pointer)),
        drop_element: offset(fake_drop as Pointer),
        receive: offset(fake_receive as Pointer),
        notify: offset(fake_notify as Pointer),
        description: Some(offset(fake_description as Pointer)),
        cards: Some(Cards {
            element: offset(fake_element as Pointer),
            space: offset(fake_space as Pointer),
            corner_size: offset(fake_corner_size as Pointer),
            padding_x: offset(fake_style::<0> as Pointer),
            padding_y: offset(fake_style::<1> as Pointer),
            corners: offset(fake_style::<2> as Pointer),
            background: offset(fake_background as Pointer),
            color: 8,
            text: offset(fake_text as Pointer),
            search_box: offset(fake_search_box as Pointer),
            on_clear: offset(fake_on_clear as Pointer),
            finish: offset(fake_finish as Pointer),
            message: SEARCH_KIND,
        }),
    };
    assert_eq!((sidebar_pages(), titles().len(), open_settings()), (vec![], 1, (vec![16, 17], 1)));
    install(found, folder).unwrap();

    // Staff keep their own page
    STAFF.set(true);
    assert_eq!(sidebar_pages(), [22]);
    assert_eq!((category_title().as_str(), page_title(25).as_str()), ("Staff Only", "Phoenix Dev"));
    assert_eq!((open_settings(), open(25)), ((vec![16, 17], 1), false));
    STAFF.set(false);

    assert_eq!(sidebar_pages(), [25]);
    assert_eq!((category_title().as_str(), page_title(25).as_str()), ("Vencord", "Plugins"));
    assert_eq!(page_title(17), "Developer");
    assert_eq!(open_settings(), (vec![16, 17, 25], 2));

    // The real Developer page stays the same, and its switches still reach Discord
    assert!(open(17));
    assert_eq!(titles(), [("Developer Mode".to_owned(), false)]);
    click("Developer Mode");
    assert_eq!((RECEIVED.get(), NOTIFIED.get()), (1, 0));

    assert!(open(25));
    let rows = |rows: &[(&str, bool)]| -> Vec<(String, bool)> {
        rows.iter().map(|(title, is_on)| ((*title).to_owned(), *is_on)).collect()
    };
    assert_eq!(
        titles(),
        rows(&[("Explain what each plugin does", true), ("First", false), ("Second", true), ("Third", true)])
    );
    draw_rows(|rows| {
        assert!(rows[0].is_on);
        assert_eq!(rows[1].description, "Does many things. The Vencord settings window has more options.");
        assert_eq!([&rows[2].description, &rows[3].description], ["Is always there.", "Is on"]);
        assert_eq!([rows[1].is_disabled, rows[2].is_disabled], [false, true]);
    });
    click("Explain what each plugin does");
    draw_rows(|rows| {
        assert!(!rows[0].is_on);
        assert_eq!(rows[1].description, "Does things. The Vencord settings window has more options.");
        assert_eq!([&rows[2].description, &rows[3].description], ["Is always there.", "Is on"]);
    });
    click("Explain what each plugin does");
    draw_rows(|rows| assert!(rows[1].description.starts_with("Does many things.")));

    click("First");
    assert_eq!(
        titles(),
        rows(&[
            ("Explain what each plugin does", true),
            ("First", true),
            ("First: A", true),
            ("Second", true),
            ("Third", true)
        ])
    );
    click("First: A");
    click("Third");
    assert_eq!(
        titles(),
        rows(&[
            ("Explain what each plugin does", true),
            ("First", true),
            ("First: A", false),
            ("Second", true),
            ("Third", false)
        ])
    );
    assert_eq!((RECEIVED.get(), NOTIFIED.get()), (1, 5));
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(folder.join("settings.json")).unwrap()).unwrap();
    assert_eq!(
        saved,
        serde_json::json!({ "Other": 5, "First": true, "First_a": false, "Third": false, "Vencord_explainPlugins": true })
    );

    // Every plugin has a card, with its options in it
    let top = [(Part::Search, 0), (Part::Row, 0)];
    assert_eq!(parts(), [&top[..], &[(Part::Box, 2), (Part::Box, 1), (Part::Box, 1)]].concat());
    draw(|elements| assert_eq!((elements[2].sizes, elements[2].color), ([32.0, 16.0, 200.0], 0x1234_56ff)));

    // Searches in the name, the explanation and the options
    let found = |text: &str| {
        search(text);
        draw(|elements| assert_eq!(elements[0].title, text));
        titles().into_iter().skip(1).map(|(title, _)| title).collect::<Vec<_>>()
    };
    assert_eq!(found("THIRD"), ["Third"]);
    assert_eq!(found("many first"), ["First", "First: A"]);
    assert_eq!(found("about a"), ["First", "First: A"]);
    assert_eq!(found(" is "), ["Second", "Third"]);
    assert_eq!(found("first third"), [""; 0]);
    assert_eq!(parts(), [&top[..], &[(Part::Text, 0)]].concat());
    // What Discord's own switches send still reaches Discord
    assert_eq!((RECEIVED.get(), NOTIFIED.get()), (1, 10));
    assert_eq!(found("").len(), 4);
    search("third");

    SEARCHING.set(true);
    assert_eq!((titles(), parts()), (vec![], vec![]));
    SEARCHING.set(false);

    assert!(open(17));
    assert_eq!(titles(), [("Developer Mode".to_owned(), false)]);
    assert!(open(25));
    assert_eq!(titles().len(), 5);
    // Other tests can still be using the log
    let _ = fs::remove_dir_all(folder);
    // Other tests use it too
    fs::create_dir_all(folder).unwrap();
}
