/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Runs `vencord.js` on a thread of its own. `host.js` provides the `phoenix` object it uses.

use std::{
    collections::HashMap,
    io::Read,
    sync::{
        OnceLock,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use rquickjs::{CatchResultExt, Context, Ctx, Function, Object, Runtime};
use serde_json::{Value, json};

use crate::{activity, events::SUBSCRIBED, files, hover_bar, timers, translate, tweaks};

const SETTINGS: &str = "settings.json";
const STORAGE: &str = "storage.json";

/// Phoenix waits for this long at most before it sends a request unchanged.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
/// The same for events. All events after it have to wait too.
const EVENT_TIMEOUT: Duration = Duration::from_millis(500);
/// The same for buttons of a message. Phoenix can't draw anything in the meantime.
const BUTTONS_TIMEOUT: Duration = Duration::from_millis(100);
/// A plugin that is stuck in a loop is stopped after this time.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(1);

pub enum Verdict {
    Send,
    Replace(String),
    Block,
}

enum Event {
    Request {
        method: String,
        path: String,
        body: String,
        reply: Sender<Verdict>,
    },
    /// An event that Discord sent
    Gateway {
        name: String,
        payload: String,
        reply: Sender<Verdict>,
    },
    /// The mouse is on a message
    Buttons {
        message: String,
        reply: Sender<Verdict>,
    },
    /// Someone clicked on a button that copies something
    Copy {
        message: String,
        label: String,
    },
    /// Someone clicked on "Translate" for a message
    Translate {
        id: u32,
        text: String,
        language: String,
    },
    /// The result of a `fetch`, as JSON
    Settle {
        id: u32,
        result: String,
    },
}

static EVENTS: OnceLock<Sender<Event>> = OnceLock::new();

thread_local! {
    static REPLIES: std::cell::RefCell<HashMap<u32, Sender<Verdict>>> = Default::default();
    static TIMERS: std::cell::RefCell<Vec<(Instant, u32)>> = Default::default();
    static DEADLINE: std::cell::Cell<Option<Instant>> = Default::default();
}

pub fn handle_request(method: &str, path: &str, body: &str) -> Verdict {
    let Some(events) = EVENTS.get() else { return Verdict::Send };
    let (reply, verdict) = channel();
    let event = Event::Request { method: method.into(), path: path.into(), body: body.into(), reply };
    if events.send(event).is_err() {
        return Verdict::Send;
    }

    verdict.recv_timeout(REQUEST_TIMEOUT).unwrap_or_else(|error| {
        if error == RecvTimeoutError::Timeout {
            files::log("warn", "[Loader] The plugins took too long, so a request was sent unchanged");
        }
        Verdict::Send
    })
}

fn fetch(url: &str, init: &str) -> Result<Value, String> {
    let init: Value = serde_json::from_str(init).unwrap_or_default();
    let mut request = ureq::http::Request::builder().uri(url).method(init["method"].as_str().unwrap_or("GET"));
    for (name, value) in init["headers"].as_object().into_iter().flatten() {
        request = request.header(name, value.as_str().unwrap_or_default());
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let request = request.body(init["body"].as_str().unwrap_or_default().to_owned()).map_err(|e| e.to_string())?;
    let mut response = agent.run(request).map_err(|e| e.to_string())?;

    let mut bytes = Vec::new();
    response.body_mut().as_reader().take(16 << 20).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(json!({ "status": response.status().as_u16(), "text": String::from_utf8_lossy(&bytes) }))
}

/// Plugins can change events, but not hold them back.
pub fn handle_event(name: &str, payload: &str) -> Verdict {
    let Some(events) = EVENTS.get() else { return Verdict::Send };
    let (reply, verdict) = channel();
    if events.send(Event::Gateway { name: name.into(), payload: payload.into(), reply }).is_err() {
        return Verdict::Send;
    }

    verdict.recv_timeout(EVENT_TIMEOUT).unwrap_or_else(|error| {
        if error == RecvTimeoutError::Timeout {
            files::log("warn", &format!("[Loader] Plugins took too long to handle {name}"));
        }
        Verdict::Send
    })
}

/// Labels and icons of the buttons that plugins have for a message, as JSON.
pub fn message_buttons(message: u64) -> Option<String> {
    let (reply, verdict) = channel();
    EVENTS.get()?.send(Event::Buttons { message: message.to_string(), reply }).ok()?;
    match verdict.recv_timeout(BUTTONS_TIMEOUT) {
        Ok(Verdict::Replace(entries)) => Some(entries),
        _ => None,
    }
}

/// Asks a plugin for what its button copies, which it gives to `hover_bar::finish_copy`.
pub fn copy(message: u64, label: &str) {
    if let Some(events) = EVENTS.get() {
        let _ = events.send(Event::Copy { message: message.to_string(), label: label.into() });
    }
}

/// Asks plugins for a translation, which they give to `translate::finish`. Returns whether they are running.
pub fn translate(id: u32, text: &str, language: &str) -> bool {
    let event = Event::Translate { id, text: text.into(), language: language.into() };
    EVENTS.get().is_some_and(|events| events.send(event).is_ok())
}

fn native_functions<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let native = Object::new(ctx.clone())?;
    native.set("log", Function::new(ctx.clone(), |level: String, text: String| files::log(&level, &text))?)?;
    native.set("saveSettings", Function::new(ctx.clone(), |text: String| files::write(SETTINGS, &text))?)?;
    native.set("saveStorage", Function::new(ctx.clone(), |text: String| files::write(STORAGE, &text))?)?;
    native.set(
        "subscribe",
        Function::new(ctx.clone(), |name: String| {
            if let Ok(mut names) = SUBSCRIBED.write() {
                names.insert(name);
            }
        })?,
    )?;
    native
        .set("holdTimer", Function::new(ctx.clone(), |timer: String, is_held: bool| timers::hold(&timer, is_held))?)?;
    native.set(
        "hideCount",
        Function::new(ctx.clone(), |count: String, is_hidden: bool| tweaks::hide_count(&count, is_hidden))?,
    )?;
    native.set(
        "usePlainFolders",
        Function::new(ctx.clone(), |is_plain: bool| {
            if let Err(error) = tweaks::use_plain_folders(is_plain) {
                files::log("error", &format!("[Loader] Could not change the icons of folders: {error}"));
            }
        })?,
    )?;
    native.set("showAllButtons", Function::new(ctx.clone(), hover_bar::show_all)?)?;
    native.set("finishCopy", Function::new(ctx.clone(), hover_bar::finish_copy)?)?;
    native.set("setTranslating", Function::new(ctx.clone(), translate::set_on)?)?;
    native.set("finishTranslation", Function::new(ctx.clone(), translate::finish)?)?;
    native.set("setActivity", Function::new(ctx.clone(), activity::set)?)?;
    native.set(
        "sleep",
        Function::new(ctx.clone(), |id: u32, ms: f64| {
            let time = Instant::now() + Duration::from_millis(ms.clamp(0.0, 3_600_000.0) as u64);
            TIMERS.with_borrow_mut(|timers| timers.push((time, id)));
        })?,
    )?;
    native.set(
        "fetch",
        Function::new(ctx.clone(), |id: u32, url: String, init: String| {
            thread::spawn(move || {
                let result = fetch(&url, &init).unwrap_or_else(|error| json!({ "error": error })).to_string();
                if let Some(events) = EVENTS.get() {
                    let _ = events.send(Event::Settle { id, result });
                }
            });
        })?,
    )?;
    native.set(
        "reply",
        Function::new(ctx.clone(), |id: u32, action: String, body: Option<String>| {
            let verdict = match (action.as_str(), body) {
                ("block", _) => Verdict::Block,
                ("replace", Some(body)) => Verdict::Replace(body),
                _ => Verdict::Send,
            };
            if let Some(reply) = REPLIES.with_borrow_mut(|replies| replies.remove(&id)) {
                let _ = reply.send(verdict);
            }
        })?,
    )?;
    Ok(native)
}

struct Engine {
    context: Context,
}

impl Engine {
    fn new() -> rquickjs::Result<Self> {
        let runtime = Runtime::new()?;
        runtime.set_memory_limit(256 << 20);
        runtime.set_max_stack_size(1 << 20);
        runtime
            .set_interrupt_handler(Some(Box::new(|| DEADLINE.get().is_some_and(|deadline| Instant::now() > deadline))));
        let context = Context::full(&runtime)?;
        Ok(Self { context })
    }

    /// Runs `script` and everything that is waiting on promises it settles.
    fn run(&self, what: &str, script: impl FnOnce(&Ctx) -> rquickjs::Result<()>) {
        DEADLINE.set(Some(Instant::now() + SCRIPT_TIMEOUT));
        self.context.with(|ctx| {
            if let Err(error) = script(&ctx).catch(&ctx) {
                files::log("error", &format!("[Loader] {what} failed: {error}"));
            }
            if ctx.drain_jobs().is_err() {
                files::log("error", &format!("[Loader] A promise failed after {what}"));
            }
        });
        DEADLINE.set(None);
    }

    fn call(&self, name: &str, arguments: impl for<'js> rquickjs::function::IntoArgs<'js>) {
        self.run(name, |ctx| {
            ctx.globals().get::<_, Object>("__host")?.get::<_, Function>(name)?.call::<_, ()>(arguments)
        });
    }

    fn serve(&self, events: &Receiver<Event>) {
        let mut next_id = 0;
        let mut settings_modified = files::modified(SETTINGS);

        loop {
            let next_timer = TIMERS.with_borrow(|timers| timers.iter().map(|(time, _)| *time).min());
            let wait = next_timer.map_or(Duration::from_secs(1), |time| {
                time.saturating_duration_since(Instant::now()).min(Duration::from_secs(1))
            });

            match events.recv_timeout(wait) {
                Ok(Event::Request { method, path, body, reply }) => {
                    next_id += 1;
                    REPLIES.with_borrow_mut(|replies| replies.insert(next_id, reply));
                    self.call("request", (next_id, method, path, body));
                }
                Ok(Event::Gateway { name, payload, reply }) => {
                    next_id += 1;
                    REPLIES.with_borrow_mut(|replies| replies.insert(next_id, reply));
                    self.call("event", (next_id, name, payload));
                }
                Ok(Event::Buttons { message, reply }) => {
                    next_id += 1;
                    REPLIES.with_borrow_mut(|replies| replies.insert(next_id, reply));
                    self.call("buttons", (next_id, message));
                }
                Ok(Event::Copy { message, label }) => self.call("copy", (message, label)),
                Ok(Event::Translate { id, text, language }) => self.call("translate", (id, text, language)),
                Ok(Event::Settle { id, result }) => self.call("settle", (id, result)),
                Err(RecvTimeoutError::Timeout) => {
                    let modified = files::modified(SETTINGS);
                    if modified != settings_modified {
                        settings_modified = modified;
                        self.call("reloadSettings", (files::read(SETTINGS).unwrap_or_default(),));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }

            let now = Instant::now();
            let due: Vec<u32> = TIMERS.with_borrow_mut(|timers| {
                let due = timers.iter().filter(|(time, _)| *time <= now).map(|(_, id)| *id).collect();
                timers.retain(|(time, _)| *time > now);
                due
            });
            for id in due {
                self.call("settle", (id, "{}"));
            }
        }
    }
}

/// The parts of Phoenix that were found, which plugins can use.
pub struct Features {
    pub events: bool,
    pub history: bool,
    pub buttons: bool,
    pub shift_buttons: bool,
    pub timers: bool,
    pub counts: bool,
    pub folders: bool,
    pub translator: bool,
}

pub fn start(bundle: String, features: Features) -> Result<(), String> {
    let (events, receiver) = channel();
    let (started, result) = channel();

    // JavaScript needs a deeper stack than threads have by default
    thread::Builder::new()
        .name("vencord".into())
        .stack_size(4 << 20)
        .spawn(move || {
            let engine = match Engine::new() {
                Ok(engine) => engine,
                Err(error) => {
                    let _ = started.send(Err(error.to_string()));
                    return;
                }
            };
            engine.run("host.js", |ctx| {
                ctx.globals().set("__native", native_functions(ctx)?)?;
                ctx.globals().set("__settings", files::read(SETTINGS).unwrap_or_default())?;
                ctx.globals().set("__storage", files::read(STORAGE).unwrap_or_default())?;
                ctx.globals().set("__hasEvents", features.events)?;
                ctx.globals().set("__hasHistory", features.history)?;
                ctx.globals().set("__hasButtons", features.buttons)?;
                ctx.globals().set("__hasShiftButtons", features.shift_buttons)?;
                ctx.globals().set("__hasTimers", features.timers)?;
                ctx.globals().set("__hasCounts", features.counts)?;
                ctx.globals().set("__hasFolders", features.folders)?;
                ctx.globals().set("__hasTranslator", features.translator)?;
                ctx.eval::<(), _>(include_str!("host.js"))
            });
            engine.run("vencord.js", |ctx| ctx.eval::<(), _>(bundle));
            let _ = started.send(Ok(()));
            engine.serve(&receiver);
        })
        .map_err(|error| error.to_string())?;

    result.recv().map_err(|error| error.to_string())??;
    EVENTS.set(events).map_err(|_| "the engine was started twice".to_owned())
}
