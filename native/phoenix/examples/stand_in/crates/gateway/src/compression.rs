/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Has the same shape as the code that unpacks events in Phoenix. The loader finds it by this file's path.

use std::mem;

#[repr(C)]
pub struct Inflater {
    output: Vec<u8>,
    unpacked: usize,
}

impl Inflater {
    pub fn new() -> Self {
        Self { output: Vec::new(), unpacked: 0 }
    }

    #[inline(never)]
    fn decompress(&mut self, data: &[u8], output: &mut Vec<u8>) -> Option<Vec<u8>> {
        let start = data.first_chunk().expect("events have at least four bytes");
        if u32::from_le_bytes(*start) == 0xfd2f_b528 {
            return Some(b"the stand-in can't decompress".to_vec());
        }
        output.extend_from_slice(data);
        self.unpacked += 1;
        None
    }

    #[inline(never)]
    pub fn inflate(&mut self, data: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
        let mut output = mem::take(&mut self.output);
        match self.decompress(data, &mut output) {
            Some(error) => Err(error),
            None => Ok(output),
        }
    }
}
