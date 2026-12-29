/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Finds functions by the text they use, because their addresses change with every Discord update.

use std::{collections::BTreeSet, fs::File, path::Path};

use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic};
use memchr::memmem;
use memmap2::Mmap;

struct Section {
    address: usize,
    size: usize,
    offset: usize,
}

pub struct Image<'a> {
    data: &'a [u8],
    header: usize,
    text: Section,
    constants: Section,
    functions: Section,
}

fn u32_at(data: &[u8], offset: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?) as usize)
}

fn u16_at(data: &[u8], offset: usize) -> Option<usize> {
    Some(u16::from_le_bytes(data.get(offset..offset + 2)?.try_into().ok()?) as usize)
}

impl<'a> Image<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        let header = u32_at(data, 0x3c)?;
        let sections = header + 24 + u16_at(data, header + 20)?;

        let find = |name: &[u8]| {
            (0..u16_at(data, header + 6)?).map(|index| sections + index * 40).find_map(|entry| {
                (data.get(entry..entry + 8)?.starts_with(name)).then_some(())?;
                Some(Section {
                    address: u32_at(data, entry + 12)?,
                    size: u32_at(data, entry + 8)?.min(u32_at(data, entry + 16)?),
                    offset: u32_at(data, entry + 20)?,
                })
            })
        };

        Some(Self {
            data,
            header,
            text: find(b".text\0")?,
            constants: find(b".rdata\0")?,
            functions: find(b".pdata\0")?,
        })
    }

    pub fn base(&self) -> Option<usize> {
        Some(u64::from_le_bytes(self.data.get(self.header + 48..self.header + 56)?.try_into().ok()?) as usize)
    }

    fn bytes(&self, section: &Section) -> Option<&'a [u8]> {
        self.data.get(section.offset..section.offset + section.size)
    }

    pub fn code(&self, address: usize, length: usize) -> Option<&'a [u8]> {
        self.bytes(&self.text)?.get(address.checked_sub(self.text.address)?..)?.get(..length)
    }

    fn function_entry(&self, index: usize) -> Option<(usize, usize)> {
        let entry = self.functions.offset + index * 12;
        Some((u32_at(self.data, entry)?, u32_at(self.data, entry + 8)?))
    }

    /// The last entry that starts at or before `address`, in the table Windows uses for unwinding.
    fn function_index(&self, address: usize) -> Option<usize> {
        let (mut low, mut high) = (0, self.functions.size / 12);
        while low < high {
            let middle = (low + high) / 2;
            let start = self.function_entry(middle)?.0;
            if start != 0 && start <= address { low = middle + 1 } else { high = middle }
        }
        low.checked_sub(1)
    }

    /// The start of the function that contains `address`.
    pub fn function_start(&self, mut address: usize) -> Option<usize> {
        for _ in 0..32 {
            let (start, unwind) = self.function_entry(self.function_index(address)?)?;
            let info = unwind.checked_sub(self.constants.address)? + self.constants.offset;
            let is_continuation = (self.data.get(info)? >> 3) & 4 != 0;
            if !is_continuation {
                return Some(start);
            }

            // A function can be split up. Its later parts point back at the part before them
            let codes = usize::from(*self.data.get(info + 2)?).next_multiple_of(2);
            address = u32_at(self.data, info + 4 + codes * 2)?;
        }
        None
    }

    fn function_end(&self, start: usize) -> Option<usize> {
        let index = self.function_index(start)?;
        (self.function_entry(index)?.0 == start).then_some(())?;
        u32_at(self.data, self.functions.offset + index * 12 + 4)
    }

    /// Where the code refers to one of the addresses.
    pub fn references(&self, targets: &[usize]) -> Option<Vec<usize>> {
        let mut references = Vec::new();
        let (Some(&first), Some(&last)) = (targets.iter().min(), targets.iter().max()) else { return Some(references) };

        for (offset, bytes) in self.bytes(&self.text)?.windows(4).enumerate() {
            // x64 code refers to addresses by their distance from the next instruction
            let distance = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as isize;
            let address = self.text.address + offset;
            let target = (address + 4).wrapping_add_signed(distance);
            if target >= first && target <= last && targets.contains(&target) {
                references.push(address);
            }
        }
        Some(references)
    }

    /// Every function that calls `function`.
    pub fn callers(&self, function: usize) -> Option<BTreeSet<usize>> {
        const CALL: u8 = 0xe8;
        let mut calls = self.references(&[function])?;
        calls.retain(|&address| self.code(address - 1, 1) == Some(&[CALL]));
        Some(calls.into_iter().filter_map(|address| self.function_start(address)).collect())
    }

    /// Every function that refers to `text`.
    pub fn functions_using(&self, text: &str) -> Option<BTreeSet<usize>> {
        self.functions_referring_to(&self.find_text(text)?)
    }

    fn functions_referring_to(&self, targets: &[usize]) -> Option<BTreeSet<usize>> {
        Some(self.references(targets)?.into_iter().filter_map(|address| self.function_start(address)).collect())
    }

    fn find_text(&self, text: &str) -> Option<Vec<usize>> {
        self.find_constant(text.as_bytes())
    }

    pub fn find_constant(&self, bytes: &[u8]) -> Option<Vec<usize>> {
        let constants = self.bytes(&self.constants)?;
        Some(memmem::find_iter(constants, bytes).map(|offset| self.constants.address + offset).collect())
    }

    pub fn constant(&self, address: usize, length: usize) -> Option<&'a [u8]> {
        self.bytes(&self.constants)?.get(address.checked_sub(self.constants.address)?..)?.get(..length)
    }

    pub fn word(&self, address: usize) -> Option<usize> {
        Some(u64::from_le_bytes(self.constant(address, 8)?.try_into().ok()?) as usize)
    }

    /// The code of the whole function that starts at `start`.
    pub fn function(&self, start: usize) -> Option<&'a [u8]> {
        self.code(start, self.function_end(start)?.checked_sub(start)?)
    }

    pub fn all_code(&self) -> Option<(usize, &'a [u8])> {
        Some((self.text.address, self.bytes(&self.text)?))
    }

    /// Rust keeps the source file, line and column of code that can panic, as a pointer to the path and its length.
    fn source_locations(&self, path: &str) -> Option<Vec<usize>> {
        let base = self.base()?;
        let constants = self.bytes(&self.constants)?;
        // Paths can have both kinds of slashes
        let name = path.rsplit('/').next()?;
        let ends: Vec<usize> = memmem::find_iter(constants, name)
            .map(|offset| offset + name.len())
            .filter(|&end| {
                let found = end.checked_sub(path.len()).map(|start| &constants[start..end]);
                found.is_some_and(|found| found.iter().map(|&b| if b == b'\\' { b'/' } else { b }).eq(path.bytes()))
            })
            .map(|end| self.constants.address + end)
            .collect();

        let words = constants.as_chunks::<8>().0.iter().map(|&word| u64::from_le_bytes(word));
        let mut locations = Vec::new();
        let mut previous = 0;
        for (index, word) in words.enumerate() {
            let (start, length) = (previous as usize, word as usize);
            if (path.len()..512).contains(&length) && start > base && ends.contains(&(start - base + length)) {
                locations.push(self.constants.address + (index - 1) * 8);
            }
            previous = word;
        }
        Some(locations)
    }
}

pub fn decode(start: usize, code: &[u8]) -> Vec<Instruction> {
    Decoder::with_ip(64, code, start as u64, DecoderOptions::NONE).into_iter().collect()
}

pub fn function(image: &Image, start: usize) -> Option<Vec<Instruction>> {
    Some(decode(start, image.function(start)?))
}

pub fn call(instruction: &Instruction) -> Option<usize> {
    (instruction.code() == Code::Call_rel32_64).then(|| instruction.near_branch_target() as usize)
}

/// The address that a `lea` loads.
pub fn loaded(instruction: &Instruction) -> Option<usize> {
    (instruction.mnemonic() == Mnemonic::Lea && instruction.is_ip_rel_memory_operand())
        .then(|| instruction.ip_rel_memory_address() as usize)
}

pub fn calls(image: &Image, start: usize) -> Option<Vec<usize>> {
    Some(function(image, start)?.iter().filter_map(call).collect())
}

/// The functions in the tables for closures that `start` uses, if the closure has this size. A table has a function to
/// drop it, its size and its alignment, and then one for each way to call it.
pub fn vtables(image: &Image, start: usize, size: usize) -> Option<Vec<[usize; 3]>> {
    const POINTER_SIZE: usize = 8;
    let base = image.base()?;
    let word = |table: usize, index: usize| image.word(table + index * POINTER_SIZE);
    let mut tables: Vec<usize> = function(image, start)?.iter().filter_map(loaded).collect();
    tables.sort_unstable();
    tables.dedup();
    tables.retain(|&table| {
        table.is_multiple_of(POINTER_SIZE)
            && [0, 1, 2].map(|index| word(table, index)) == [Some(0), Some(size), Some(POINTER_SIZE)]
    });
    let functions = |table: usize| {
        let [a, b, c] = [3, 4, 5].map(|index| word(table, index)?.checked_sub(base));
        let functions = [a?, b?, c?];
        functions.iter().all(|&start| image.code(start, 1).is_some()).then_some(functions)
    };
    Some(tables.into_iter().filter_map(functions).collect())
}

pub fn only<T>(found: impl IntoIterator<Item = T>) -> Option<T> {
    let mut found = found.into_iter();
    found.next().filter(|_| found.next().is_none())
}

/// The file of a program. Reading that instead of the running program doesn't add all of its code to Discord's memory use.
pub struct Program(Mmap);

impl Program {
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|error| error.to_string())?;
        unsafe { Mmap::map(&file) }.map(Self).map_err(|error| error.to_string())
    }

    pub fn find<T>(&self, find: impl FnOnce(&Image) -> Option<T>) -> Result<T, String> {
        Image::parse(&self.0)
            .and_then(|image| find(&image))
            .ok_or_else(|| "the program has an unexpected structure".into())
    }

    /// Every function that refers to `text`, as offsets from the start of the loaded program.
    pub fn functions_using(&self, text: &str) -> Result<BTreeSet<usize>, String> {
        self.find(|image| image.functions_using(text))
    }

    /// Every function from a Rust source file that has `bytes` in its code.
    pub fn functions_from(&self, source: &str, bytes: [u8; 4]) -> Result<BTreeSet<usize>, String> {
        self.find(|image| {
            let mut functions = image.functions_referring_to(&image.source_locations(source)?)?;
            functions.retain(|&start| {
                let code = image.function_end(start).and_then(|end| image.code(start, end - start));
                code.is_some_and(|code| memmem::find(code, &bytes).is_some())
            });
            Some(functions)
        })
    }

    pub fn callers(&self, function: usize) -> Result<BTreeSet<usize>, String> {
        self.find(|image| image.callers(function))
    }

    pub fn code(&self, address: usize, length: usize) -> Option<&[u8]> {
        Image::parse(&self.0)?.code(address, length)
    }

    /// The code of the function that starts at an address.
    pub fn function(&self, start: usize) -> Option<&[u8]> {
        Image::parse(&self.0)?.function(start)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        path::{Path, PathBuf},
        thread,
        time::Instant,
    };

    use crate::{find, found::Known};

    fn check(program: &Path) {
        // Stands in for the library
        let library = env::current_exe().unwrap();
        let search = || {
            let start = Instant::now();
            let known = Known::read(program, &library);
            let found = find(program, &known);
            (found, known.save(), start.elapsed())
        };
        let (found, count, time) = search();
        println!("{} in {time:?}: {found:x?}", program.display());
        // The next time, it knows everything
        let (again, new, time) = search();
        println!("again in {time:?}");
        assert_eq!((count, new, format!("{again:?}")), (9, 0, format!("{found:?}")));

        assert_eq!(found.requests.unwrap().len(), 2);
        found.events.unwrap();
        found.history.unwrap();
        assert!(found.bar.unwrap().list_buttons.is_some());
        let page = found.page.unwrap();
        assert!(page.cards.is_some() && page.description.is_some());
        found.timers.unwrap();
        found.counts.unwrap();
        found.folders.unwrap();
        found.translator.unwrap();
    }

    /// Shows whether the loader still supports the versions of Phoenix that are installed, without starting them.
    #[test]
    fn supports_installed_versions() {
        // Other tests change the file with what was found
        let _alone = crate::found::tests::alone();
        thread::scope(|scope| {
            for (folder, program) in [("Discord", "Discord.exe"), ("DiscordCanary", "DiscordCanary.exe")] {
                let root = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap()).join(folder);
                for build in fs::read_dir(root).into_iter().flatten().flatten() {
                    let path = build.path().join(program);
                    if build.file_name().to_string_lossy().starts_with("phoenix-") && path.exists() {
                        scope.spawn(move || check(&path));
                    }
                }
            }
        });
    }
}
