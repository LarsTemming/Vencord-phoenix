/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Remembers where things are in a version of Phoenix. Searching the whole program takes seconds, in which Discord
//! already signs in and downloads the first messages.

use std::{
    collections::BTreeMap,
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read},
    path::Path,
    sync::Mutex,
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    files,
    shared::{FOUND, read},
};

/// What was found in one program.
#[derive(Clone, Default, Deserialize, Serialize)]
struct Entry {
    /// Changes with every version of the program and of this library, because both decide what gets found
    version: String,
    found: BTreeMap<String, Value>,
}

/// By the path of the program. Different versions of Discord can be installed.
type Entries = BTreeMap<String, Entry>;

fn entries() -> Entries {
    read(FOUND).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn version_of(program: &Path, library: &Path) -> io::Result<String> {
    // The header has the time or a hash of the build, and the size of every part
    const HEADER: u64 = 4096;
    let mut hasher = DefaultHasher::new();
    let mut bytes = Vec::new();
    for (path, length) in [(program, HEADER), (library, u64::MAX)] {
        let file = File::open(path)?;
        let data = file.metadata()?;
        (data.len(), data.modified()?).hash(&mut hasher);
        bytes.clear();
        file.take(length).read_to_end(&mut bytes)?;
        bytes.hash(&mut hasher);
    }
    Ok(format!("{:016x}", hasher.finish()))
}

pub struct Known {
    program: String,
    /// `None` if it can't be told apart from other versions. Then nothing is remembered.
    version: Option<String>,
    old: BTreeMap<String, Value>,
    new: Mutex<BTreeMap<String, Value>>,
}

impl Known {
    pub fn read(program: &Path, library: &Path) -> Self {
        let name = program.to_string_lossy().into_owned();
        let version = version_of(program, library).ok();
        let old = entries().remove(&name).filter(|entry| Some(&entry.version) == version.as_ref());
        Self { program: name, version, old: old.unwrap_or_default().found, new: Mutex::default() }
    }

    /// What `find` found before, or finds now. It runs again every time if it fails.
    pub fn get<T: DeserializeOwned + Serialize>(
        &self,
        what: &str,
        find: impl FnOnce() -> Result<T, String>,
    ) -> Result<T, String> {
        if let Some(found) = self.old.get(what).and_then(|old| T::deserialize(old).ok()) {
            return Ok(found);
        }
        let found = find()?;
        if let (Ok(mut new), Ok(value)) = (self.new.lock(), serde_json::to_value(&found)) {
            new.insert(what.to_owned(), value);
        }
        Ok(found)
    }

    /// Returns how many things weren't known yet.
    pub fn save(self) -> usize {
        // Tests search several programs at the same time
        static SAVING: Mutex<()> = Mutex::new(());
        let _saving = SAVING.lock();
        let new = self.new.into_inner().unwrap_or_default();
        let count = new.len();
        if let Some(version) = self.version
            && count > 0
        {
            let mut entries = entries();
            // Discord's updater removes old versions
            entries.retain(|program, _| Path::new(program).exists());
            entries.insert(self.program, Entry { version, found: self.old.into_iter().chain(new).collect() });
            if let Ok(text) = serde_json::to_string(&entries) {
                files::write(FOUND, &text);
            }
        }
        count
    }
}

#[cfg(test)]
pub mod tests {
    use std::{
        fs,
        sync::{MutexGuard, PoisonError},
    };

    use super::*;
    use crate::shared::DATA_DIR;

    static ALONE: Mutex<()> = Mutex::new(());

    pub fn alone() -> MutexGuard<'static, ()> {
        ALONE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[test]
    fn remembers_what_it_found() {
        let _alone = alone();
        let _ = fs::remove_file(DATA_DIR.join(FOUND));
        let [program, library, other] = ["program", "library", "other"].map(|name| DATA_DIR.join(name));
        for path in [&program, &library, &other] {
            fs::write(path, "1").unwrap();
        }
        let missing = || Err::<usize, _>("missing".to_owned());
        let search = |program: &Path, number: usize| {
            let known = Known::read(program, &library);
            let result = (known.get("a", || Ok([number])), known.get("b", missing));
            (result.0.unwrap()[0], result.1.is_err(), known.save())
        };

        assert_eq!(search(&program, 1), (1, true, 1));
        assert_eq!(search(&program, 2), (1, true, 0));
        assert_eq!(search(&other, 3), (3, true, 1));
        assert_eq!(search(&program, 4), (1, true, 0));

        // An update of Discord or Vencord
        fs::write(&program, "2").unwrap();
        assert_eq!(search(&program, 5), (5, true, 1));
        fs::write(&library, "2").unwrap();
        assert_eq!(search(&program, 6), (6, true, 1));

        // Something else than expected
        let known = Known::read(&program, &library);
        assert_eq!(known.get("a", || Ok("text".to_owned())), Ok("text".to_owned()));
        fs::write(DATA_DIR.join(FOUND), "{").unwrap();
        assert_eq!(search(&program, 7), (7, true, 1));

        fs::remove_file(&other).unwrap();
        fs::write(&program, "3").unwrap();
        assert_eq!(search(&program, 8), (8, true, 1));
        assert_eq!(entries().len(), 1);
    }
}
