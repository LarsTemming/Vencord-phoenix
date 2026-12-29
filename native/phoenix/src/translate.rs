/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Lets plugins translate messages.
//!
//! Phoenix can translate a message itself, and shows the result in its place until you revert it. Only Discord's staff has
//! that, because a server of Discord makes the translation. While a plugin translates, a button of `hover_bar` starts the
//! same task as the entry in the menu for staff, and this gives Phoenix the plugin's text in place of a request to that
//! server. Nothing else for staff changes, and neither does the menu.

use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    ffi::c_void,
    mem::ManuallyDrop,
    panic::catch_unwind,
    path::Path,
    sync::{
        Arc, Mutex, Once, OnceLock,
        atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicUsize, Ordering},
    },
};

use iced_x86::{Mnemonic, OpKind, Register};
use memchr::memmem;
use serde::{Deserialize, Serialize};

use crate::{
    engine, files,
    locate::{Image, Program, calls, function, only, vtables},
    memory::{self, RawVec},
};

static IS_ON: AtomicBool = AtomicBool::new(false);
/// Translations that a plugin is working on
static WAITING: Mutex<BTreeMap<u32, Arc<Translation>>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// Phoenix also has other features with the same check and request, which stay as they are.
    static IS_TRANSLATING_MESSAGE: Cell<bool> = const { Cell::new(false) };
}

/// Where things are in the version of Phoenix that is running.
#[derive(Debug, Deserialize, Serialize)]
pub struct Translator {
    /// `Future::poll` of the task that translates a message
    run_task: usize,
    /// Returns an error for people who aren't staff
    check_staff: usize,
    /// Makes the request
    request: usize,
    /// Where a message has its text
    text: usize,
    /// What the entries in the menu for staff use
    actions: Actions<usize>,
}

/// Functions to start and revert a translation, as offsets or as something to call
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
struct Actions<Session, GetHandle = Session, GetState = Session, Run = Session> {
    /// Finds what belongs to the account that a window is for
    session: Session,
    get_handle: GetHandle,
    /// Tells whether a message is translated
    get_state: GetState,
    start: Run,
    revert: Run,
}

type Functions = Actions<GetSession, GetHandle, GetState, Run>;

/// The window and the app
type GetSession = unsafe extern "C-unwind" fn(*mut c_void, *mut c_void) -> *const u8;
/// This has Rust's own calling convention, which returns both parts in registers.
type GetHandle = unsafe fn(*const u8) -> Handle;
type GetState = unsafe extern "C-unwind" fn(*const u8, u64) -> u8;
/// The message, an optional language, and the app
type Run = unsafe extern "C-unwind" fn(*const Target, *const Language, *mut c_void);

/// Refers to a session that may be gone by the time it is used
#[repr(C)]
struct Handle(usize, usize);

#[repr(C)]
struct Target {
    session: Handle,
    channel: u64,
    message: u64,
}

/// Zeros for the language that Discord is in, or the one that someone picked for translations
type Language = [usize; 8];

/// Where a session has what `GetState` needs
const STORE: usize = 32;
const TRANSLATING: u8 = 1;
const TRANSLATED: u8 = 2;

static ACTIONS: OnceLock<Functions> = OnceLock::new();
/// Messages that show a translation
static SHOWN: Mutex<BTreeSet<u64>> = Mutex::new(BTreeSet::new());

type RunTask = unsafe extern "C-unwind" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void;
type CheckStaff = unsafe extern "C-unwind" fn(*mut i32, *const c_void) -> *mut i32;
/// The client, a text and a language. This has Rust's own calling convention, which returns both parts in registers.
type Request = unsafe fn(*const c_void, *const u8, usize, *const u8, usize) -> BoxedFuture;

static RUN_TASK: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static CHECK_STAFF: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static REQUEST: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static TEXT: AtomicUsize = AtomicUsize::new(0);

/// `Result<(), Error>` without an error
const OK: i32 = -1;

/// `Pin<Box<dyn Future>>`
#[repr(C)]
struct BoxedFuture {
    data: *const Translation,
    vtable: &'static FutureVtable,
}

#[repr(C)]
struct FutureVtable {
    drop: unsafe extern "C-unwind" fn(*const Translation),
    size: usize,
    align: usize,
    poll: unsafe extern "C-unwind" fn(*mut Output, *const Translation, *const TaskContext) -> *mut Output,
}

/// Phoenix doesn't free the memory of a box with nothing in it, so that `drop` can give up the reference instead.
static FUTURE: FutureVtable = FutureVtable { drop: drop_translation, size: 0, align: 1, poll: poll_translation };

/// `Poll<Result<Option<String>, Error>>`
#[repr(C)]
struct Output {
    kind: isize,
    text: RawVec,
    error: [usize; 11],
}

const READY: isize = -1;
const PENDING: isize = -2;
const _: () = assert!(size_of::<Output>() == 0x78);

/// The start of `std::task::Context`
#[repr(C)]
struct TaskContext {
    waker: *const Waker,
}

/// `std::task::Waker`, as laid out in Phoenix. It tells Phoenix to poll the task again.
#[repr(C)]
struct Waker {
    vtable: *const WakerVtable,
    data: *const c_void,
}

#[repr(C)]
struct WakerVtable {
    clone: unsafe fn(*const c_void) -> Waker,
    wake: unsafe fn(*const c_void),
    wake_by_ref: unsafe fn(*const c_void),
    drop: unsafe fn(*const c_void),
}

/// Wakers can be used from any thread.
unsafe impl Send for Waker {}

impl Waker {
    /// Copies the waker of a task, if it looks like one.
    unsafe fn of(context: *const TaskContext) -> Option<Self> {
        let words = |address: *const u8, count: usize| {
            let bytes = memory::read(address, count * 8)?;
            Some(bytes.as_chunks::<8>().0.iter().map(|&word| usize::from_le_bytes(word)).collect::<Vec<_>>())
        };
        let waker = words(context.cast(), 1)?[0] as *const Self;
        let vtable = words(waker.cast(), 1)?[0];
        let is_known =
            memory::is_in_program(vtable) && words(vtable as *const u8, 4)?.into_iter().all(memory::is_in_program);
        is_known.then(|| unsafe { ((*(*waker).vtable).clone)((*waker).data) })
    }

    fn wake(self) {
        let waker = ManuallyDrop::new(self);
        unsafe { ((*waker.vtable).wake)(waker.data) };
    }
}

impl Drop for Waker {
    fn drop(&mut self) {
        unsafe { ((*self.vtable).drop)(self.data) };
    }
}

struct Translation {
    id: u32,
    original: String,
    state: Mutex<State>,
}

enum State {
    Waiting(Option<Waker>),
    Done(String),
}

impl Translation {
    fn start(original: String, language: &str) -> Arc<Self> {
        static LAST_ID: AtomicU32 = AtomicU32::new(0);
        let id = LAST_ID.fetch_add(1, Ordering::Relaxed) + 1;
        let translation = Arc::new(Self { id, original, state: Mutex::new(State::Waiting(None)) });
        if let Ok(mut waiting) = WAITING.lock() {
            waiting.insert(id, translation.clone());
        }
        if !engine::translate(id, &translation.original, language) {
            finish(id, translation.original.clone());
        }
        translation
    }

    /// Returns the text once it is there, and otherwise has the task polled again when it is.
    unsafe fn poll(&self, context: *const TaskContext) -> Option<String> {
        let Ok(mut state) = self.state.lock() else { return Some(self.original.clone()) };
        if let State::Done(text) = &*state {
            return Some(text.clone());
        }
        let Some(waker) = (unsafe { Waker::of(context) }) else {
            files::log("error", "[Loader] Could not translate, because Phoenix's tasks have changed");
            return Some(self.original.clone());
        };
        let previous = std::mem::replace(&mut *state, State::Waiting(Some(waker)));
        // Wakers run code of Phoenix, which shouldn't happen while this is locked
        drop(state);
        drop(previous);
        None
    }
}

/// Called by plugins.
pub fn set_on(is_on: bool) {
    IS_ON.store(is_on, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    IS_ON.load(Ordering::Relaxed) && ACTIONS.get().is_some()
}

/// Whether a message was translated with the button.
pub fn is_translated(message: u64) -> bool {
    SHOWN.lock().is_ok_and(|shown| shown.contains(&message))
}

/// Translates a message, or shows the original again. Only works on the thread of the window.
pub unsafe fn toggle(window: *mut c_void, app: *mut c_void, channel: u64, message: u64) {
    let Some(actions) = ACTIONS.get() else { return };
    let session = unsafe { (actions.session)(window, app) };
    if session.is_null() {
        return;
    }
    let state = unsafe { (actions.get_state)(session.add(STORE), message) };
    if state == TRANSLATING {
        return;
    }

    // Someone can log out in between, so what Phoenix says is more reliable than `SHOWN`
    let is_translated = state == TRANSLATED;
    if let Ok(mut shown) = SHOWN.lock() {
        if is_translated {
            shown.remove(&message)
        } else {
            shown.insert(message)
        };
    }
    let run = if is_translated { actions.revert } else { actions.start };
    let language: Language = [0; 8];
    unsafe { run(&Target { session: (actions.get_handle)(session), channel, message }, &language, app) };
}

/// Called by plugins, with the text to show in place of the message's.
pub fn finish(id: u32, text: String) {
    let translation = WAITING.lock().ok().and_then(|mut waiting| waiting.remove(&id));
    let Some(translation) = translation else { return };
    let previous = translation.state.lock().map(|mut state| std::mem::replace(&mut *state, State::Done(text)));
    if let Ok(State::Waiting(Some(waker))) = previous {
        waker.wake();
    }
}

fn guard<T>(what: impl FnOnce() -> Option<T> + std::panic::UnwindSafe) -> Option<T> {
    static FAILED: Once = Once::new();
    catch_unwind(what).unwrap_or_else(|_| {
        FAILED.call_once(|| files::log("error", "[Loader] Could not translate a message"));
        None
    })
}

unsafe extern "C-unwind" fn drop_translation(translation: *const Translation) {
    guard(|| {
        let translation = unsafe { Arc::from_raw(translation) };
        // The task can stop before the text is there
        let waiting = WAITING.lock().ok()?.remove(&translation.id);
        drop(waiting);
        Some(())
    });
}

unsafe extern "C-unwind" fn poll_translation(
    output: *mut Output,
    translation: *const Translation,
    context: *const TaskContext,
) -> *mut Output {
    let result = guard(|| unsafe { Some((*translation).poll(context)) }).unwrap_or(Some(String::new()));
    let empty = RawVec { capacity: 0, data: std::ptr::dangling_mut(), length: 0 };
    let (kind, text) = match result {
        Some(text) => (READY, RawVec::from_text(&text).unwrap_or(empty)),
        None => (PENDING, empty),
    };
    unsafe { output.write(Output { kind, text, error: [0; 11] }) };
    output
}

unsafe fn text_from(data: *const u8, length: usize) -> Option<String> {
    if length == 0 {
        return Some(String::new());
    }
    (length <= 1 << 20).then_some(())?;
    String::from_utf8(memory::read(data, length)?).ok()
}

/// Whether a message has more than an attachment or a sticker. Its text is an `Arc<str>`.
pub unsafe fn has_text(message: *const u8) -> Option<bool> {
    const COUNTS: usize = 16;
    let bytes = memory::read(unsafe { message.add(TEXT.load(Ordering::Acquire)) }, 16)?;
    let [data, length] = [&bytes[..8], &bytes[8..]].map(|word| usize::from_le_bytes(word.try_into().unwrap()));
    let text = unsafe { text_from((data + COUNTS) as *const u8, length) }?;
    Some(!text.trim().is_empty())
}

unsafe extern "C-unwind" fn run_task(output: *mut c_void, task: *mut c_void, context: *mut c_void) -> *mut c_void {
    struct Reset(bool);
    impl Drop for Reset {
        fn drop(&mut self) {
            IS_TRANSLATING_MESSAGE.set(self.0);
        }
    }

    let original: RunTask = unsafe { std::mem::transmute(RUN_TASK.load(Ordering::Acquire)) };
    let _reset = Reset(IS_TRANSLATING_MESSAGE.replace(true));
    unsafe { original(output, task, context) }
}

fn is_ours() -> bool {
    IS_TRANSLATING_MESSAGE.get() && IS_ON.load(Ordering::Relaxed)
}

unsafe extern "C-unwind" fn check_staff(output: *mut i32, state: *const c_void) -> *mut i32 {
    if is_ours() {
        unsafe { output.write(OK) };
        return output;
    }
    let original: CheckStaff = unsafe { std::mem::transmute(CHECK_STAFF.load(Ordering::Acquire)) };
    unsafe { original(output, state) }
}

unsafe fn request(
    client: *const c_void,
    text: *const u8,
    text_length: usize,
    language: *const u8,
    language_length: usize,
) -> BoxedFuture {
    if is_ours() {
        let translation = guard(|| unsafe {
            Some(Translation::start(text_from(text, text_length)?, &text_from(language, language_length)?))
        });
        // An empty text leaves the message as it is
        let translation = translation.unwrap_or_else(|| {
            let state = Mutex::new(State::Done(String::new()));
            Arc::new(Translation { id: 0, original: String::new(), state })
        });
        return BoxedFuture { data: Arc::into_raw(translation), vtable: &FUTURE };
    }
    let original: Request = unsafe { std::mem::transmute(REQUEST.load(Ordering::Acquire)) };
    unsafe { original(client, text, text_length, language, language_length) }
}

/// The offset of a message's text, if this function starts by getting it.
fn text_offset(code: &[u8]) -> Option<usize> {
    // mov rcx, [rdx + text]; mov rdx, [rdx + length]; add rcx, 16
    let start = memmem::find(code.get(..64)?, &[0x48, 0x8b, 0x8a])?;
    let code = code.get(start..start + 18)?;
    (code[7..10] == [0x48, 0x8b, 0x92] && code[14..] == [0x48, 0x83, 0xc1, 0x10]).then_some(())?;
    let [text, length] = [3, 10].map(|at| u32::from_le_bytes([code[at], code[at + 1], code[at + 2], code[at + 3]]));
    (length == text + 8 && text < 0x1000).then_some(text as usize)
}

fn search(image: &Image) -> Option<Translator> {
    // How the task uses what it gets: `mov dword ptr [rsi], OK`, `mov rax, [vtable + poll]`, `cmp dword ptr [output],
    // PENDING`, and copying an `Output` with `mov ecx, 15; rep movsq`
    const SET_OK: [u8; 6] = [0xc7, 0x06, 0xff, 0xff, 0xff, 0xff];
    const LOAD_POLL: [u8; 4] = [0x48, 0x8b, 0x42, 0x18];
    const COPY_OUTPUT: [u8; 8] = [0xb9, 15, 0, 0, 0, 0xf3, 0x48, 0xa5];
    let has = |start: usize, parts: &[&[u8]]| {
        image.function(start).is_some_and(|code| parts.iter().all(|part| memmem::find(code, part).is_some()))
    };
    let is_compared = |code: &[u8]| code.windows(7).any(|code| code[..2] == [0x83, 0xbd] && code[6] == PENDING as u8);

    let check_staff = only(image.functions_using("AI features are staff only")?)?;
    has(check_staff, &[&SET_OK]).then_some(())?;
    // Other functions can have the same text
    let tasks = image.functions_using("the message has no text to translate")?.into_iter().filter_map(|start| {
        let steps: BTreeSet<usize> = calls(image, start)?.into_iter().collect();
        let is_known = steps.contains(&check_staff)
            && has(start, &[&LOAD_POLL, &COPY_OUTPUT])
            && is_compared(image.function(start)?);
        is_known.then_some((start, steps))
    });
    let (run_task, steps) = only(tasks)?;
    // "/ai/translate" is written in two parts that overlap
    let request = only(steps.into_iter().filter(|&start| has(start, &[b"/ai/tran", b"ranslate"])))?;

    let entries = image.functions_using("Revert Translation")?;
    let checks: BTreeSet<(usize, usize, usize)> = entries
        .into_iter()
        .filter_map(|start| Some((start, calls(image, start)?)))
        .flat_map(|(start, steps)| steps.into_iter().map(move |step| (start, step)))
        .filter_map(|(start, step)| Some((start, step, text_offset(image.function(step)?)?)))
        .collect();
    let (make_entry, check, text) = only(checks)?;
    Some(Translator { run_task, check_staff, request, text, actions: search_actions(image, make_entry, check)? })
}

/// Finds what the entry in the menu for staff does. `check` is what it does first, to see if there is an entry.
fn search_actions(image: &Image, make_entry: usize, check: usize) -> Option<Actions<usize>> {
    let steps = calls(image, make_entry)?;
    let get_state = *steps.get(steps.iter().position(|&step| step == check)? + 1)?;
    // mov bl, TRANSLATED; mov bl, TRANSLATING; cmp al, TRANSLATED
    let code = image.function(get_state)?;
    let is_state = [TRANSLATED, TRANSLATING].iter().all(|&state| memmem::find(code, &[0xb3, state]).is_some())
        && memmem::find(image.function(make_entry)?, &[0x3c, TRANSLATED]).is_some();
    is_state.then_some(())?;

    let runs = |start: usize| {
        let tables = vtables(image, start, size_of::<Target>()).unwrap_or_default();
        tables.into_iter().filter(|table| table[1] == table[2]).map(|table| table[1]).collect::<BTreeSet<_>>()
    };
    let start = only(runs(make_entry))?;
    let revert = only(steps.into_iter().flat_map(runs).collect::<BTreeSet<_>>())?;

    // Both first look up the session, and then get its store with `lea rax, [rcx + STORE]; ret`
    let steps = calls(image, revert)?;
    (image.code(*steps.get(1)?, 5)? == [0x48, 0x8d, 0x41, STORE as u8, 0xc3]).then_some(())?;
    let sessions = *calls(image, steps[0])?.first()?;
    let session = only(image.callers(sessions)?.into_iter().filter(|&start| takes_window(image, start) == Some(true)))?;

    let handles: BTreeSet<usize> = image
        .callers(make_entry)?
        .into_iter()
        .filter_map(|start| {
            let steps = calls(image, start)?;
            Some(steps[steps.iter().position(|&step| step == make_entry)?.checked_sub(1)?])
        })
        .collect();
    let get_handle = only(handles)?;
    // push rsi; sub rsp, 32; mov rsi, [rcx + 48]; add rcx, 32; call; mov rdx, rax; mov rax, rsi
    let code = image.code(get_handle, 24)?;
    let is_handle = code[..14] == [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x8b, 0x71, 0x30, 0x48, 0x83, 0xc1, 0x20, 0xe8]
        && code[18..] == [0x48, 0x89, 0xc2, 0x48, 0x89, 0xf0];
    is_handle.then_some(Actions { session, get_handle, get_state, start, revert })
}

/// Whether a function starts by reading the id of a window, which are two numbers far into it.
fn takes_window(image: &Image, start: usize) -> Option<bool> {
    let code = function(image, start)?;
    let loads: Vec<u64> = code
        .iter()
        .take(16)
        .filter(|instruction| {
            instruction.mnemonic() == Mnemonic::Mov
                && instruction.op0_register().is_gpr32()
                && instruction.op1_kind() == OpKind::Memory
                && instruction.memory_base() == Register::RCX
        })
        .map(|instruction| instruction.memory_displacement64())
        .collect();
    Some(matches!(loads[..], [index, version] if index > 0x1000 && version == index + 4))
}

pub fn find(program: &Path) -> Result<Translator, String> {
    Program::open(program)?.find(search)
}

pub fn install(translator: Translator) -> Result<(), String> {
    TEXT.store(translator.text, Ordering::Release);
    memory::hook(translator.request, request as *mut c_void, &REQUEST)?;
    memory::hook(translator.check_staff, check_staff as *mut c_void, &CHECK_STAFF)?;
    memory::hook(translator.run_task, run_task as *mut c_void, &RUN_TASK)?;

    let Actions { session, get_handle, get_state, start, revert } = translator.actions;
    // There is only a button once this is set, when everything it needs is ready
    let functions = unsafe {
        Functions {
            session: std::mem::transmute::<*mut u8, GetSession>(memory::address(session)),
            get_handle: std::mem::transmute::<*mut u8, GetHandle>(memory::address(get_handle)),
            get_state: std::mem::transmute::<*mut u8, GetState>(memory::address(get_state)),
            start: std::mem::transmute::<*mut u8, Run>(memory::address(start)),
            revert: std::mem::transmute::<*mut u8, Run>(memory::address(revert)),
        }
    };
    ACTIONS.set(functions).map_err(|_| "translations were hooked twice".to_owned())
}

#[cfg(test)]
pub mod tests {
    use std::{
        arch::asm,
        task::{Context, Wake},
    };

    use super::*;

    /// Calls it with the registers that Phoenix uses, like `request_like_phoenix`.
    #[unsafe(naked)]
    unsafe extern "C" fn handle_like_phoenix() {
        std::arch::naked_asm!("lea rax, [rcx + 1]", "lea rdx, [rcx + 2]", "ret")
    }

    static RAN: Mutex<Vec<(&str, u64, u64)>> = Mutex::new(Vec::new());
    static STATE: AtomicU32 = AtomicU32::new(0);

    unsafe fn ran(what: &'static str, target: *const Target, language: *const Language, app: *mut c_void) {
        let (Target { session, channel, message }, language) = unsafe { (&*target, *language) };
        assert_eq!((session.0, session.1, app as usize, language), (1001, 1002, 7, [0; 8]));
        RAN.lock().unwrap().push((what, *channel, *message));
    }

    unsafe extern "C-unwind" fn start(target: *const Target, language: *const Language, app: *mut c_void) {
        unsafe { ran("start", target, language, app) };
    }

    unsafe extern "C-unwind" fn revert(target: *const Target, language: *const Language, app: *mut c_void) {
        unsafe { ran("revert", target, language, app) };
    }

    unsafe extern "C-unwind" fn session(window: *mut c_void, app: *mut c_void) -> *const u8 {
        assert_eq!((window as usize, app as usize), (6, 7));
        std::ptr::without_provenance(1000)
    }

    unsafe extern "C-unwind" fn state(store: *const u8, message: u64) -> u8 {
        assert_eq!((store as usize, message), (1000 + STORE, 20));
        STATE.load(Ordering::Relaxed) as u8
    }

    /// Whether this is on and where a text is are the same for all tests.
    pub fn alone() -> std::sync::MutexGuard<'static, ()> {
        static TESTS: Mutex<()> = Mutex::new(());
        TESTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_text_offset(offset: usize) {
        TEXT.store(offset, Ordering::Release);
    }

    /// Tests share `ACTIONS`, because it can't be set again.
    pub fn use_fake_actions() {
        ACTIONS.get_or_init(|| Functions {
            session,
            get_handle: unsafe { std::mem::transmute::<unsafe extern "C" fn(), GetHandle>(handle_like_phoenix) },
            get_state: state,
            start,
            revert,
        });
    }

    /// Runs something as if messages have this state. Returns what it did, and whether message 20 is translated now.
    pub fn with_state(state: u8, run: impl FnOnce()) -> (Vec<(&'static str, u64, u64)>, bool) {
        STATE.store(state.into(), Ordering::Relaxed);
        run();
        (std::mem::take(&mut *RAN.lock().unwrap()), is_translated(20))
    }

    #[test]
    fn starts_and_reverts() {
        let _alone = alone();
        use_fake_actions();
        let click = |state: u8| {
            let [window, app] = [6, 7].map(std::ptr::without_provenance_mut);
            with_state(state, || unsafe { toggle(window, app, 10, 20) })
        };
        assert_eq!(click(0), (vec![("start", 10, 20)], true));
        assert_eq!(click(TRANSLATING), (vec![], true));
        assert_eq!(click(TRANSLATED), (vec![("revert", 10, 20)], false));
    }

    unsafe extern "C-unwind" fn staff_only(output: *mut i32, _: *const c_void) -> *mut i32 {
        unsafe { output.write(7) };
        output
    }

    unsafe fn no_request(client: *const c_void, _: *const u8, _: usize, _: *const u8, last: usize) -> BoxedFuture {
        assert_eq!((client as usize, last), (1, 2));
        BoxedFuture { data: std::ptr::null(), vtable: &FUTURE }
    }

    /// Does what Phoenix's task does before it waits: check and then request, with the results in `output`.
    unsafe extern "C-unwind" fn task(output: *mut c_void, _: *mut c_void, _: *mut c_void) -> *mut c_void {
        let output = output.cast::<(i32, Option<BoxedFuture>)>();
        unsafe {
            check_staff(&raw mut (*output).0, std::ptr::null());
            (*output).1 = Some(request(std::ptr::dangling(), "é".as_ptr(), 2, "nl".as_ptr(), 2));
        }
        output.cast()
    }

    /// Calls it with the registers that Phoenix uses, which Rust doesn't guarantee for its own calling convention.
    unsafe fn request_like_phoenix(text: &str, language: &str) -> (*const Translation, *const FutureVtable) {
        let (data, vtable);
        unsafe {
            asm!(
                "sub rsp, 48",
                "mov [rsp + 32], {length}",
                "call {request}",
                "add rsp, 48",
                length = in(reg) language.len(),
                request = in(reg) request as *const c_void,
                in("rcx") 1,
                inlateout("rdx") text.as_ptr() => vtable,
                in("r8") text.len(),
                in("r9") language.as_ptr(),
                lateout("rax") data,
                clobber_abi("C"),
            );
        }
        (data, vtable)
    }

    struct Count(AtomicU32);

    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn poll(future: &BoxedFuture, context: &Context) -> Option<String> {
        let mut output = std::mem::MaybeUninit::<Output>::uninit();
        unsafe {
            (future.vtable.poll)(output.as_mut_ptr(), future.data, (&raw const *context).cast());
            let Output { kind, text, .. } = output.assume_init();
            match kind {
                PENDING => None,
                READY => Some(String::from_raw_parts(text.data, text.length, text.capacity)),
                _ => panic!("unknown kind {kind}"),
            }
        }
    }

    #[test]
    fn translates_only_messages() {
        let _alone = alone();
        RUN_TASK.store(task as *mut c_void, Ordering::Release);
        CHECK_STAFF.store(staff_only as *mut c_void, Ordering::Release);
        REQUEST.store(no_request as *mut c_void, Ordering::Release);

        let run = |run: RunTask| {
            let mut output: (i32, Option<BoxedFuture>) = (0, None);
            unsafe { run((&raw mut output).cast(), std::ptr::null_mut(), std::ptr::null_mut()) };
            (output.0, output.1.unwrap())
        };
        assert_eq!(run(run_task).0, 7);
        assert!(run(run_task).1.data.is_null());

        set_on(true);
        // Other features with the same check
        assert_eq!(run(task).0, 7);
        assert!(run(task).1.data.is_null());

        IS_TRANSLATING_MESSAGE.set(true);
        let (data, vtable) = unsafe { request_like_phoenix("hé", "nl") };
        IS_TRANSLATING_MESSAGE.set(false);
        assert!(std::ptr::eq(vtable, &FUTURE));
        assert_eq!(unsafe { &(*data).original }, "hé");
        unsafe { drop_translation(data) };

        let count = Arc::new(Count(AtomicU32::new(0)));
        let waker = count.clone().into();
        let context = Context::from_waker(&waker);
        let start = || {
            let (result, future) = run(run_task);
            assert_eq!(result, OK);
            // Without an engine it is done right away, so this starts over
            let id = unsafe { &*future.data }.id;
            assert_eq!(poll(&future, &context).as_deref(), Some("é"));
            let translation = unsafe { &*future.data };
            *translation.state.lock().unwrap() = State::Waiting(None);
            unsafe { Arc::increment_strong_count(future.data) };
            WAITING.lock().unwrap().insert(id, unsafe { Arc::from_raw(future.data) });
            (id, future)
        };

        let (id, future) = start();
        assert_eq!(poll(&future, &context), None);
        assert_eq!(poll(&future, &context), None);
        assert_eq!(Arc::strong_count(&count), 3);
        assert_eq!(count.0.load(Ordering::Relaxed), 0);
        let from_plugin = std::thread::spawn(move || finish(id, "hallo é".into()));
        from_plugin.join().unwrap();
        assert_eq!(count.0.load(Ordering::Relaxed), 1);
        assert_eq!(Arc::strong_count(&count), 2);
        assert_eq!(poll(&future, &context).as_deref(), Some("hallo é"));
        unsafe { (future.vtable.drop)(future.data) };

        // Closing the channel drops the task, and the plugin's answer comes too late
        let (id, future) = start();
        assert_eq!(poll(&future, &context), None);
        unsafe { (future.vtable.drop)(future.data) };
        assert_eq!(Arc::strong_count(&count), 2);
        finish(id, "too late".into());
        assert_eq!(count.0.load(Ordering::Relaxed), 1);
        assert!(WAITING.lock().unwrap().is_empty());

        // Something that isn't a waker
        let (_, future) = start();
        let wrong = [0_usize; 2];
        let wrong = [wrong.as_ptr()];
        let output = unsafe { &mut *Box::into_raw(Box::new([0_usize; 15])) };
        unsafe { (future.vtable.poll)((&raw mut *output).cast(), future.data, wrong.as_ptr().cast()) };
        assert_eq!(output[0] as isize, READY);
        assert_eq!(output[3], 2);
        unsafe { (future.vtable.drop)(future.data) };
        set_on(false);
    }

    #[test]
    fn finds_text() {
        let _alone = alone();
        set_text_offset(8);
        let has = |text: &str| {
            let text = [&[0; 16], text.as_bytes()].concat();
            let message = [0, text.as_ptr() as usize, text.len() - 16];
            unsafe { has_text(message.as_ptr().cast()) }
        };
        assert_eq!([has("hi"), has(" \n"), has("")], [Some(true), Some(false), Some(false)]);
    }
}
