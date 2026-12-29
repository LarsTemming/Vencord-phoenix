/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! The plugins in `plugins.json`, which is made together with `vencord.js`, and the settings that the user chose for them.
//! Vencord applies changes to the settings file while Discord runs.

use std::{
    fs,
    path::Path,
    time::{Duration, Instant, SystemTime},
};

use serde_json::{Map, Value};

use crate::shared;

const FILE: &str = "settings.json";
/// Waits for the user to stop typing before saving
const SAVE_DELAY: Duration = Duration::from_millis(500);

pub enum Kind {
    Switch,
    Text { is_multiline: bool },
    Number { min: Option<f64>, max: Option<f64> },
    Slider { min: f64, max: f64 },
    Select(Vec<(String, String)>),
}

pub struct Setting {
    pub key: String,
    pub title: String,
    pub description: String,
    pub default: Value,
    pub kind: Kind,
}

pub struct Plugin {
    pub name: String,
    pub description: String,
    /// What it does and how to use it, in more detail
    pub help: String,
    pub is_on_by_default: bool,
    /// Can't be turned off, only its settings can
    pub is_required: bool,
    pub settings: Vec<Setting>,
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn read_setting(value: &Value) -> Option<Setting> {
    let kind = match value["type"].as_str()? {
        "switch" => Kind::Switch,
        "text" => Kind::Text { is_multiline: value["multiline"] == true },
        "number" => Kind::Number { min: value["min"].as_f64(), max: value["max"].as_f64() },
        "slider" => Kind::Slider { min: value["min"].as_f64()?, max: value["max"].as_f64()? },
        "select" => {
            Kind::Select(value["options"].as_array()?.iter().map(|o| (text(o, "value"), text(o, "label"))).collect())
        }
        _ => return None,
    };
    let default = value["default"].clone();
    Some(Setting {
        key: text(value, "key"),
        title: text(value, "title"),
        description: text(value, "description"),
        default,
        kind,
    })
}

/// `folder` is where Vencord is installed.
pub fn read_plugins(folder: &Path) -> Result<Vec<Plugin>, String> {
    let path = folder.join("plugins.json");
    let missing = |error: &dyn std::fmt::Display| format!("Could not read {}: {error}", path.display());
    let list = fs::read_to_string(&path).map_err(|error| missing(&error))?;
    let list: Vec<Value> = serde_json::from_str(&list).map_err(|error| missing(&error))?;
    let read_plugin = |plugin: &Value| Plugin {
        name: text(plugin, "name"),
        description: text(plugin, "description"),
        help: text(plugin, "help"),
        is_on_by_default: plugin["default"] == true,
        is_required: plugin["required"] == true,
        settings: plugin["settings"].as_array().into_iter().flatten().filter_map(read_setting).collect(),
    };
    Ok(list.iter().map(read_plugin).collect())
}

pub struct Values {
    values: Map<String, Value>,
    read_at: Option<SystemTime>,
    /// Keys that are not in the file yet, and when the last of them changed
    changed: Vec<String>,
    changed_at: Instant,
    pub error: Option<String>,
}

impl Values {
    pub fn read() -> Self {
        let mut values =
            Self { values: Map::new(), read_at: None, changed: Vec::new(), changed_at: Instant::now(), error: None };
        values.reload();
        values
    }

    fn read_file(&mut self) -> Option<Map<String, Value>> {
        let text = shared::read(FILE).unwrap_or_default();
        if text.trim().is_empty() {
            return Some(Map::new());
        }
        match serde_json::from_str(&text) {
            Ok(values) => Some(values),
            Err(error) => {
                self.error = Some(format!("settings.json has a mistake in it, so nothing can be saved: {error}"));
                None
            }
        }
    }

    /// Picks up changes that Vencord or the user made to the file.
    pub fn reload(&mut self) {
        let modified = shared::modified(FILE);
        if self.changed.is_empty() && (self.read_at.is_none() || modified != self.read_at) {
            self.read_at = modified;
            self.error = None;
            if let Some(values) = self.read_file() {
                self.values = values;
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn is_on(&self, key: &str, default: bool) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    pub fn set(&mut self, key: &str, value: Value) {
        self.values.insert(key.to_owned(), value);
        if !self.changed.iter().any(|changed| changed == key) {
            self.changed.push(key.to_owned());
        }
        self.changed_at = Instant::now();
    }

    /// Returns how long to wait before calling this again.
    pub fn save_later(&mut self) -> Option<Duration> {
        if self.changed.is_empty() {
            return None;
        }
        let wait = SAVE_DELAY.saturating_sub(self.changed_at.elapsed());
        if wait.is_zero() {
            self.save();
            return None;
        }
        Some(wait)
    }

    pub fn save(&mut self) {
        if self.changed.is_empty() {
            return;
        }
        // Only what changed here, because Vencord can save other settings in the meantime
        let Some(mut values) = self.read_file() else { return };
        for key in &self.changed {
            values.insert(key.clone(), self.values[key].clone());
        }
        let text = serde_json::to_string_pretty(&values).unwrap_or_default();
        match shared::save(FILE, &text) {
            Ok(()) => {
                self.changed.clear();
                self.values = values;
                self.read_at = shared::modified(FILE);
                self.error = None;
            }
            Err(error) => {
                self.changed_at = Instant::now();
                self.error = Some(format!("Could not save settings.json: {error}"));
            }
        }
    }
}
