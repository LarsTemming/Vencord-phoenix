/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Adds a page with Vencord's plugins to Discord's own settings.
//!
//! Phoenix has a page number for its developers that does nothing, in a category that only Discord's staff can see. Vencord
//! shows that category under its own name. Its page opens another Developer page, with the rows replaced by Vencord's. The
//! rows are made by Discord, so they look and work like all others, but send messages that only Vencord handles. Every plugin
//! has its own card, below a search box.

mod cards;
mod find;
mod find_cards;
#[cfg(test)]
mod tests;

use std::{
    cell::Cell,
    ffi::c_void,
    mem::{offset_of, transmute},
    path::Path,
    ptr::{null, null_mut},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
    time::{Duration, Instant},
};

use minhook::MinHook;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;

pub use self::find::{Found, find};
use crate::{
    files,
    memory::{RawVec, allocate, free, grow, is_block},
    settings::{Kind, Plugin, Values, read_plugins},
};

/// The numbers of Discord's pages
const DEVELOPER: u8 = 17;
const PAGE: u8 = 25;

/// The row that Vencord's rows copy their looks from
const MODEL: &str = "set-devmode";
const MODEL_ID: &str = "developer_mode";

/// Where the number of a view is in what opening a page returns
const OPENED_VIEW: usize = 16;

/// The switch above the plugins. Its name in `settings.json` can't be one of a plugin.
const EXPLAIN: &str = "Vencord_explainPlugins";

/// How Discord shows the descriptions of its switches
const DESCRIPTION_STYLE: u16 = 15;
const DESCRIPTION_COLOR: u32 = 2;

const RELOAD_INTERVAL: Duration = Duration::from_secs(1);

type Pointer = *mut c_void;

/// `SharedString`, or the lack of one
#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
    kind: usize,
    data: *const u8,
    length: usize,
}

impl Text {
    const NONE: Self = Self { kind: 0xff, data: null(), length: 0 };

    const fn new(text: &'static str) -> Self {
        Self { kind: 0x18, data: text.as_ptr(), length: text.len() }
    }
}

/// `Rc<dyn Any>` points to this. The rows keep it, and it is never freed.
#[repr(C)]
struct Message {
    strong: Cell<usize>,
    weak: Cell<usize>,
    key: &'static str,
    value: bool,
}

#[repr(C)]
struct MessageTable {
    drop: extern "C" fn(Pointer),
    size: usize,
    align: usize,
    type_id: extern "C" fn(*mut [u64; 2]) -> *mut [u64; 2],
}

extern "C" fn drop_message(_: Pointer) {}

extern "C" fn message_type(out: *mut [u64; 2]) -> *mut [u64; 2] {
    // Only has to differ from the types in Phoenix, which are hashes
    unsafe { out.write([u64::from_le_bytes(*b"Vencord "), u64::from_le_bytes(*b"settings")]) };
    out
}

static MESSAGE_TABLE: MessageTable = MessageTable {
    drop: drop_message,
    size: size_of::<Message>() - offset_of!(Message, key),
    align: align_of::<Message>(),
    type_id: message_type,
};

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ViewId {
    number: u32,
    generation: u32,
}

/// A context in Phoenix, for a view
#[repr(C)]
struct ViewContext {
    app: Pointer,
    view: ViewId,
}

type OpenPage = unsafe extern "C-unwind" fn(Pointer, Pointer, Pointer, Pointer) -> Pointer;

/// The functions of a closure that opens a page
#[repr(C)]
#[derive(Clone, Copy)]
struct OpenTable {
    drop: usize,
    size: usize,
    align: usize,
    call_once: usize,
    call_mut: usize,
    call: OpenPage,
}

/// What Discord passes along when it adds the row of Developer Mode. These are references, so other rows can use them too.
#[derive(Clone, Copy)]
struct Search {
    context: Pointer,
    arguments: [Pointer; 2],
}

thread_local! {
    /// Discord's staff can see the real page, which stays as it is. That is known once the list of pages was drawn.
    static IS_STAFF: Cell<bool> = const { Cell::new(false) };
    static IS_SHOWN: Cell<bool> = const { Cell::new(false) };
    static IS_BUILDING: Cell<bool> = const { Cell::new(false) };
    /// The Developer page that was opened as Vencord's
    static VIEW: Cell<Option<ViewId>> = const { Cell::new(None) };
    static THEME: Cell<Pointer> = const { Cell::new(null_mut()) };
    static SEARCH: Cell<Option<Search>> = const { Cell::new(None) };
    static MESSAGE: Cell<*const Message> = const { Cell::new(null()) };
}

struct Row {
    /// Its name in `settings.json`
    key: &'static str,
    title: &'static str,
    description: &'static str,
    /// Replaces the description while the plugins are explained
    help: &'static str,
    is_on_by_default: bool,
    is_required: bool,
    turn_off: *const Message,
    turn_on: *const Message,
    options: Vec<Row>,
}

struct Page {
    base: usize,
    found: Found,
    /// Discord's, and a copy that opens Vencord's page
    developer: OpenTable,
    ours: OpenTable,
    /// Shows what every plugin does in more detail
    explain: Row,
    rows: Vec<Row>,
    values: Mutex<(Values, Instant)>,
}

// The messages in it are only used on Phoenix's main thread
unsafe impl Send for Page {}
unsafe impl Sync for Page {}

static STATE: OnceLock<Page> = OnceLock::new();
static IS_READY: AtomicBool = AtomicBool::new(false);

fn page() -> Option<&'static Page> {
    if IS_READY.load(Ordering::Acquire) { STATE.get() } else { None }
}

fn keep(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

impl Row {
    fn new(key: &str, title: String, description: String, is_on_by_default: bool) -> Self {
        let key = keep(key.to_owned());
        let message = |value| -> *const Message {
            // More owners than there can ever be, so that Discord doesn't free it
            Box::leak(Box::new(Message { strong: Cell::new(1 << 40), weak: Cell::new(1 << 40), key, value }))
        };
        Self {
            key,
            title: keep(title),
            description: keep(description),
            is_on_by_default,
            help: "",
            is_required: false,
            turn_off: message(false),
            turn_on: message(true),
            options: Vec::new(),
        }
    }

    /// Whether the search box is empty, or has text that is about this plugin
    fn is_found(&self) -> bool {
        let options = self.options.iter().flat_map(|option| [option.title, option.description]);
        cards::is_found(&[self.title, self.description, self.help].into_iter().chain(options).collect::<Vec<_>>())
    }

    fn for_plugin(plugin: &Plugin) -> Self {
        let has_more = plugin.settings.iter().any(|setting| !matches!(setting.kind, Kind::Switch));
        let complete = |text: &str| {
            let end = if text.ends_with(['.', '!', '?', '"']) { "" } else { "." };
            let more =
                if has_more { format!("{end} The Vencord settings window has more options.") } else { String::new() };
            format!("{text}{more}")
        };
        // Either one can be missing
        let or = |text: &str, other: &str| complete(if text.is_empty() { other } else { text });

        let switches = plugin.settings.iter().filter(|setting| matches!(setting.kind, Kind::Switch));
        let options = switches.map(|setting| {
            let title = format!("{}: {}", plugin.name, setting.title);
            Self::new(&setting.key, title, setting.description.clone(), setting.default == true)
        });
        let options = options.collect();
        let description = or(&plugin.description, &plugin.help);
        let help = keep(or(&plugin.help, &plugin.description));
        let row = Self::new(&plugin.name, plugin.name.clone(), description, plugin.is_on_by_default);
        Self { is_required: plugin.is_required, help, options, ..row }
    }
}

macro_rules! originals {
    ($($name:ident: fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        $(
            mod $name {
                pub static ORIGINAL: super::AtomicPtr<super::c_void> = super::AtomicPtr::new(std::ptr::null_mut());
            }
            /// What Discord's function does without Vencord
            #[allow(clippy::too_many_arguments)]
            fn $name() -> unsafe extern "C-unwind" fn($($argument),*) $(-> $result)? {
                unsafe { transmute($name::ORIGINAL.load(Ordering::Acquire)) }
            }
        )*
    };
}

originals! {
    label: fn(*mut Text, u8) -> *mut Text;
    filter: fn(*mut RawVec, *mut [usize; 4]) -> *mut RawVec;
    header: fn(*mut Header, *const u32) -> *mut Header;
    build: fn(Pointer, *const ViewContext, Pointer, Pointer) -> Pointer;
    row: fn(*mut RowId, *mut RowTitle, u16, usize, *mut RowDetails, u8, u8, Pointer) -> Pointer;
    switch: fn(Pointer, Pointer, Pointer, u8, u8, *const Message, *const MessageTable, Pointer) -> Pointer;
    wrap: fn(Pointer, *const u8, usize, Pointer, Pointer, Pointer) -> Pointer;
    children: fn(Pointer, *mut RawVec) -> Pointer;
    receive: fn(Pointer, *const Received, Pointer, Pointer);
}

static INSERT_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

#[repr(C)]
struct Header {
    level: u32,
    title: Text,
}

#[repr(C)]
struct RowId {
    data: *const u8,
    length: usize,
    kind: usize,
    unused: usize,
}

#[repr(C)]
struct RowTitle {
    title: Text,
    label: Text,
}

#[repr(C)]
struct RowDetails {
    /// The element with the description, which the row then owns, or null
    extra: Pointer,
    /// Only for screen readers
    description: Text,
}

/// `&Rc<dyn Any>`
#[repr(C)]
struct Received {
    message: *const Message,
    table: *const MessageTable,
}

unsafe extern "C-unwind" fn on_label(out: *mut Text, number: u8) -> *mut Text {
    if number == PAGE && IS_SHOWN.get() {
        unsafe { out.write(Text::new("Plugins")) };
        return out;
    }
    unsafe { label()(out, number) }
}

unsafe extern "C-unwind" fn on_filter(out: *mut RawVec, pages: *mut [usize; 4]) -> *mut RawVec {
    let first = unsafe { (*pages)[0] };
    let result = unsafe { filter()(out, pages) };
    if let Some(page) = page()
        && first == page.base + page.found.category_pages
    {
        let list = unsafe { &mut *out };
        let is_staff = list.length != 0 || list.capacity != 0;
        IS_STAFF.set(is_staff);
        IS_SHOWN.set(!is_staff);
        if !is_staff && let Some(data) = allocate(8) {
            unsafe { data.write(PAGE) };
            *list = RawVec { capacity: 8, data, length: 1 };
        }
    }
    result
}

unsafe extern "C-unwind" fn on_header(out: *mut Header, category: *const u32) -> *mut Header {
    let is_ours = page().is_some_and(|page| category as usize == page.base + page.found.category);
    if is_ours && IS_SHOWN.get() {
        let level = if unsafe { *category } == 1 { 3 } else { 2 };
        unsafe { out.write(Header { level, title: Text::new("Vencord") }) };
        return out;
    }
    unsafe { header()(out, category) }
}

/// When the settings open, Discord makes a list of what opens each page. Vencord's isn't in it, so that one is added next to
/// the Developer page.
extern "C-unwind" fn before_insert(list: Pointer, number: u32, closure: *const Cell<usize>, table: *const OpenTable) {
    let Some(page) = page() else { return };
    if number as u8 != DEVELOPER || table as usize != page.base + page.found.open_table || IS_STAFF.get() {
        return;
    }
    let insert: unsafe extern "C-unwind" fn(Pointer, u32, *const Cell<usize>, *const OpenTable) -> Pointer =
        unsafe { transmute(INSERT_ORIGINAL.load(Ordering::Acquire)) };
    unsafe {
        // It starts with the number of owners, and now has one more
        (*closure).set((*closure).get() + 1);
        insert(list, PAGE.into(), closure, &page.ours);
    }
}

/// The original returns its result in two registers, so it has to return straight to its caller.
#[unsafe(naked)]
unsafe extern "C" fn on_insert() {
    std::arch::naked_asm!(
        "push rcx",
        "push rdx",
        "push r8",
        "push r9",
        "sub rsp, 40",
        "call {before}",
        "add rsp, 40",
        "pop r9",
        "pop r8",
        "pop rdx",
        "pop rcx",
        "jmp qword ptr [rip + {original}]",
        before = sym before_insert,
        original = sym INSERT_ORIGINAL,
    )
}

/// Every time a page opens, it gets a new view. This remembers which one is Vencord's.
unsafe extern "C-unwind" fn open_page(out: Pointer, closure: Pointer, app: Pointer, d: Pointer) -> Pointer {
    // Only pages that Vencord added get here
    let page = STATE.get().unwrap();
    let result = unsafe { (page.developer.call)(out, closure, app, d) };
    let view = unsafe { out.byte_add(OPENED_VIEW).cast::<ViewId>().read() };
    VIEW.set(IS_SHOWN.get().then_some(view));
    cards::clear_query();
    result
}

fn redraw(page: &Page, app: Pointer) {
    if let Some(view) = VIEW.get() {
        let notify: unsafe extern "C-unwind" fn(Pointer, u32, u32) =
            unsafe { transmute(page.base + page.found.notify) };
        unsafe { notify(app, view.number, view.generation) };
    }
}

unsafe extern "C-unwind" fn on_build(state: Pointer, context: *const ViewContext, c: Pointer, d: Pointer) -> Pointer {
    if page().is_some() {
        THEME.set(null_mut());
        SEARCH.set(None);
        IS_BUILDING.set(VIEW.get() == Some(unsafe { (*context).view }));
    }
    let result = unsafe { build()(state, context, c, d) };
    IS_BUILDING.set(false);
    result
}

#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn on_row(
    id: *mut RowId,
    title: *mut RowTitle,
    a: u16,
    b: usize,
    details: *mut RowDetails,
    is_on: u8,
    is_disabled: u8,
    theme: Pointer,
) -> Pointer {
    if IS_BUILDING.get() {
        let id = unsafe { &*id };
        if id.length == MODEL.len() && unsafe { std::slice::from_raw_parts(id.data, id.length) } == MODEL.as_bytes() {
            THEME.set(theme);
        }
    }
    unsafe { row()(id, title, a, b, details, is_on, is_disabled, theme) }
}

unsafe extern "C-unwind" fn on_wrap(
    context: Pointer,
    id: *const u8,
    length: usize,
    element: Pointer,
    a: Pointer,
    b: Pointer,
) -> Pointer {
    if IS_BUILDING.get()
        && length == MODEL_ID.len()
        && unsafe { std::slice::from_raw_parts(id, length) } == MODEL_ID.as_bytes()
    {
        SEARCH.set(Some(Search { context, arguments: [a, b] }));
    }
    unsafe { wrap()(context, id, length, element, a, b) }
}

/// Gives a switch that Vencord makes its own message.
#[allow(clippy::too_many_arguments)]
unsafe extern "C-unwind" fn on_switch(
    id: Pointer,
    label: Pointer,
    options: Pointer,
    is_on: u8,
    is_disabled: u8,
    mut message: *const Message,
    mut table: *const MessageTable,
    theme: Pointer,
) -> Pointer {
    let ours = MESSAGE.replace(null());
    if !ours.is_null() {
        // Discord just made this one for the switch and nothing else has it
        if unsafe { (*message).strong.get() } == 1 {
            free(message.cast_mut().cast());
        }
        (message, table) = (ours, &raw const MESSAGE_TABLE);
    }
    unsafe { switch()(id, label, options, is_on, is_disabled, message, table, theme) }
}

fn make_description(page: &Page, text: &'static str, theme: Pointer) -> Pointer {
    let Some(offset) = page.found.description else { return null_mut() };
    let make: unsafe extern "C-unwind" fn(u16, u32, u32, *mut Text, Pointer) -> Pointer =
        unsafe { transmute(page.base + offset) };
    unsafe { make(DESCRIPTION_STYLE, DESCRIPTION_COLOR, 0, &mut Text::new(text), theme) }
}

/// Makes a row, or nothing if the search hides it.
fn make_row(
    page: &Page,
    item: &Row,
    description: &'static str,
    is_on: bool,
    theme: Pointer,
    search: Search,
) -> Pointer {
    let make = |anchor: &'static str| unsafe {
        let mut id = RowId { data: item.key.as_ptr(), length: item.key.len(), kind: 0, unused: 0 };
        let mut title = RowTitle { title: Text::new(item.title), label: Text::NONE };
        let mut details =
            RowDetails { extra: make_description(page, description, theme), description: Text::new(description) };
        MESSAGE.set(if is_on { item.turn_off } else { item.turn_on });
        let element = row()(&mut id, &mut title, 0xffff, 0, &mut details, is_on.into(), item.is_required.into(), theme);
        MESSAGE.set(null());
        wrap()(search.context, anchor.as_ptr(), anchor.len(), element, search.arguments[0], search.arguments[1])
    };
    let element = make(item.key);
    if element.is_null() { make(MODEL_ID) } else { element }
}

fn make_rows(page: &Page) -> Vec<Pointer> {
    let (theme, Some(search)) = (THEME.get(), SEARCH.get()) else { return Vec::new() };
    if theme.is_null() {
        return Vec::new();
    }
    let Ok(mut values) = page.values.lock() else { return Vec::new() };
    if values.1.elapsed() >= RELOAD_INTERVAL {
        values.0.reload();
        values.1 = Instant::now();
    }

    let make = |item: &Row, description, is_on| make_row(page, item, description, is_on, theme, search);
    let is_explained = values.0.is_on(EXPLAIN, page.explain.is_on_by_default);
    let explain = make(&page.explain, page.explain.description, is_explained);
    // Discord's own search hides rows too
    let has_search = !explain.is_null();
    let mut elements = Vec::new();
    if has_search && let Some(cards) = &page.found.cards {
        elements.extend(cards.make_search_box(page, theme));
    }
    elements.push(explain);

    let mut has_plugins = false;
    for item in page.rows.iter().filter(|item| item.is_found()) {
        has_plugins = true;
        let is_on = item.is_required || values.0.is_on(item.key, item.is_on_by_default);
        let mut rows = vec![make(item, if is_explained { item.help } else { item.description }, is_on)];
        for option in item.options.iter().filter(|_| is_on) {
            rows.push(make(option, option.description, values.0.is_on(option.key, option.is_on_by_default)));
        }
        rows.retain(|row| !row.is_null());
        let card = page.found.cards.as_ref().filter(|_| !rows.is_empty());
        match card.and_then(|cards| cards.make_card(page, &rows, theme)) {
            Some(card) => elements.push(card),
            None => elements.extend(rows),
        }
    }
    if has_search
        && !has_plugins
        && let Some(cards) = &page.found.cards
    {
        elements.push(cards.make_text(page, "No plugins match your search.", theme));
    }
    elements.retain(|element| !element.is_null());
    elements
}

/// Replaces the rows of the Developer page. Only the list changes hands, so its memory has to stay Discord's.
fn replace_rows(page: &Page, list: &mut RawVec) {
    let drop_element: unsafe extern "C-unwind" fn(*mut Pointer) =
        unsafe { transmute(page.base + page.found.drop_element) };
    let size = list.capacity.saturating_mul(size_of::<Pointer>());
    if list.length > list.capacity || !is_block(list.data, size) {
        return;
    }

    let elements = make_rows(page);
    let old = list.data.cast::<Pointer>();
    for index in 0..std::mem::take(&mut list.length) {
        unsafe { drop_element(old.add(index)) };
    }
    if elements.len() > list.capacity
        && let Some(data) = grow(list.data, elements.len() * size_of::<Pointer>())
    {
        (list.data, list.capacity) = (data, elements.len());
    }
    let data = list.data.cast::<Pointer>();
    for mut element in elements {
        if list.length < list.capacity {
            unsafe { data.add(list.length).write(element) };
            list.length += 1;
        } else {
            unsafe { drop_element(&mut element) };
        }
    }
}

unsafe extern "C-unwind" fn with_children(element: Pointer, list: *mut RawVec, return_address: usize) -> Pointer {
    if IS_BUILDING.get()
        && let Some(page) = page()
        && return_address == page.base + page.found.after_children
    {
        IS_BUILDING.set(false);
        replace_rows(page, unsafe { &mut *list });
    }
    unsafe { children()(element, list) }
}

/// Phoenix uses this function for many lists. The one that matters is known by where it returns to.
#[unsafe(naked)]
unsafe extern "C" fn on_children() {
    std::arch::naked_asm!("mov r8, [rsp]", "jmp {with_children}", with_children = sym with_children)
}

unsafe extern "C-unwind" fn on_receive(closure: Pointer, received: *const Received, window: Pointer, app: Pointer) {
    let received = unsafe { &*received };
    if !std::ptr::eq(received.table, &MESSAGE_TABLE) {
        // Nothing else on this page sends what the search box does
        if let Some(page) = page()
            && let Some(cards) = &page.found.cards
            && cards::receive_query(cards, received)
        {
            return redraw(page, app);
        }
        return unsafe { receive()(closure, received, window, app) };
    }

    let (Some(page), message) = (page(), unsafe { &*received.message }) else { return };
    if let Ok(mut values) = page.values.lock() {
        let values = &mut values.0;
        values.reload();
        values.set(message.key, message.value.into());
        values.save();
        if let Some(error) = &values.error {
            files::log("error", &format!("[Settings] {error}"));
        }
    }
    redraw(page, app);
}

/// `folder` is where Vencord is installed.
pub fn install(found: Found, folder: &Path) -> Result<(), String> {
    let base = unsafe { GetModuleHandleW(null()) } as usize;
    let hooks: [(usize, Pointer, &AtomicPtr<c_void>); 10] = [
        (found.label, on_label as Pointer, &label::ORIGINAL),
        (found.filter, on_filter as Pointer, &filter::ORIGINAL),
        (found.header, on_header as Pointer, &header::ORIGINAL),
        (found.insert, on_insert as Pointer, &INSERT_ORIGINAL),
        (found.build, on_build as Pointer, &build::ORIGINAL),
        (found.row, on_row as Pointer, &row::ORIGINAL),
        (found.switch, on_switch as Pointer, &switch::ORIGINAL),
        (found.wrap, on_wrap as Pointer, &wrap::ORIGINAL),
        (found.children, on_children as Pointer, &children::ORIGINAL),
        (found.receive, on_receive as Pointer, &receive::ORIGINAL),
    ];

    if found.description.is_none() {
        files::log("warn", "[Loader] The plugins in Discord's settings have no descriptions, because those changed");
    }
    if found.cards.is_none() {
        files::log(
            "warn",
            "[Loader] The plugins in Discord's settings have no cards and search box, because those changed",
        );
    }
    let rows = read_plugins(folder)?.iter().map(Row::for_plugin).collect();
    let description = "Shows how every plugin on this page works, instead of a short description.".to_owned();
    let explain = Row::new(EXPLAIN, "Explain what each plugin does".to_owned(), description, true);
    let values = Mutex::new((Values::read(), Instant::now()));
    let developer = unsafe { ((base + found.open_table) as *const OpenTable).read() };
    let ours = OpenTable { call: open_page, ..developer };
    STATE.set(Page { base, found, developer, ours, explain, rows, values }).map_err(|_| "it was added twice")?;

    for (offset, detour, original) in &hooks {
        let target = (base + offset) as Pointer;
        let trampoline = unsafe { MinHook::create_hook(target, *detour) }.map_err(|status| format!("{status:?}"))?;
        original.store(trampoline, Ordering::Release);
    }
    // Until all of them work, every hook only calls the original
    for (offset, ..) in &hooks {
        unsafe { MinHook::enable_hook((base + offset) as Pointer) }.map_err(|status| format!("{status:?}"))?;
    }
    IS_READY.store(true, Ordering::Release);
    Ok(())
}
