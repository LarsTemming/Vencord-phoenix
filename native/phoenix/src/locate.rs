/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Finds functions by the text they use, because their addresses change with every Discord update.

use std::{collections::BTreeSet, fs::File, path::Path};

use memchr::memmem;
use memmap2::Mmap;

struct Section {
    address: usize,
    size: usize,
    offset: usize,
}

struct Image<'a> {
    data: &'a [u8],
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

        Some(Self { data, text: find(b".text\0")?, constants: find(b".rdata\0")?, functions: find(b".pdata\0")? })
    }

    fn bytes(&self, section: &Section) -> Option<&'a [u8]> {
        self.data.get(section.offset..section.offset + section.size)
    }

    fn function_entry(&self, index: usize) -> Option<(usize, usize)> {
        let entry = self.functions.offset + index * 12;
        Some((u32_at(self.data, entry)?, u32_at(self.data, entry + 8)?))
    }

    /// The start of the function that contains `address`, from the table Windows uses for unwinding.
    fn function_start(&self, mut address: usize) -> Option<usize> {
        for _ in 0..32 {
            let (mut low, mut high) = (0, self.functions.size / 12);
            while low < high {
                let middle = (low + high) / 2;
                let start = self.function_entry(middle)?.0;
                if start != 0 && start <= address { low = middle + 1 } else { high = middle }
            }

            let (start, unwind) = self.function_entry(low.checked_sub(1)?)?;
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

    /// Starts of all functions that refer to `text`.
    fn functions_using(&self, text: &[u8]) -> Option<BTreeSet<usize>> {
        let targets: Vec<usize> = memmem::find_iter(self.bytes(&self.constants)?, text)
            .map(|offset| self.constants.address + offset)
            .collect();
        let code = self.bytes(&self.text)?;

        let mut functions = BTreeSet::new();
        for (offset, bytes) in code.windows(4).enumerate() {
            // x64 code refers to constants by their distance from the next instruction
            let distance = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as isize;
            let address = self.text.address + offset;
            if targets.iter().any(|&target| (address + 4).wrapping_add_signed(distance) == target) {
                functions.extend(self.function_start(address));
            }
        }
        Some(functions)
    }
}

/// Offsets from the start of a loaded program of every function that refers to `text`.
pub fn functions_using(program: &Path, text: &str) -> Result<BTreeSet<usize>, String> {
    let file = File::open(program).map_err(|error| error.to_string())?;
    // Reading the file instead of the running program doesn't add all of its code to Discord's memory use
    let data = unsafe { Mmap::map(&file) }.map_err(|error| error.to_string())?;

    Image::parse(&data)
        .and_then(|image| image.functions_using(text.as_bytes()))
        .ok_or_else(|| format!("{} has an unexpected structure", program.display()))
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::PathBuf};

    /// Shows whether the loader still supports the versions of Phoenix that are installed, without starting them.
    #[test]
    fn finds_the_request_functions_of_installed_versions() {
        for (folder, program) in [("Discord", "Discord.exe"), ("DiscordCanary", "DiscordCanary.exe")] {
            let root = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap()).join(folder);
            for build in fs::read_dir(root).into_iter().flatten().flatten() {
                let program = build.path().join(program);
                if build.file_name().to_string_lossy().starts_with("phoenix-") && program.exists() {
                    let functions = super::functions_using(&program, crate::requests::MARKER).unwrap();
                    println!("{}: {functions:x?}", program.display());
                    assert_eq!(functions.len(), 2);
                }
            }
        }
    }
}
