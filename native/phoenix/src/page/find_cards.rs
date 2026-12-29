/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Finds what the cards and the search box on the settings page are made with. Discord has both on its page with
//! authorized apps, so all of it comes from the code of that page.

use std::collections::BTreeSet;

use iced_x86::{Code, Instruction, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

use super::{DESCRIPTION_COLOR, DESCRIPTION_STYLE, cards::SEARCH_BOX_SIZE};
use crate::locate::{Image, call, function, loaded};

pub const APP: &str = "authed-app-row";
pub const SEARCH: &str = "authed-apps-search";
pub const SEARCH_PARENT: &str = "authed-apps-search-box";
const NOTHING_FOUND: &str = "INTEGRATIONS_SEARCH_NO_MATCH";

/// Offsets from the start of the loaded program. Styles are `fn(element, value) -> element`.
#[derive(Debug, Deserialize, Serialize)]
pub struct Cards {
    /// `fn() -> element`
    pub element: usize,
    /// `fn(steps) -> pixels`, and the same for the sizes of corners
    pub space: usize,
    pub corner_size: usize,
    pub padding_x: usize,
    pub padding_y: usize,
    pub corners: usize,
    pub background: usize,
    /// Where the color of a card is in a theme
    pub color: usize,
    /// `fn(text, null text, style, theme) -> element`
    pub text: usize,
    /// `fn(out, id, id length, value)`
    pub search_box: usize,
    /// `fn(out, search box, message)`, sets what the button to clear it sends
    pub on_clear: usize,
    /// `fn(search box, theme) -> element`
    pub finish: usize,
    /// How messages with the text of the search box start
    pub message: u64,
}

fn position(image: &Image, code: &[Instruction], text: &str) -> Option<usize> {
    code.iter().position(|i| loaded(i).and_then(|at| image.constant(at, text.len())) == Some(text.as_bytes()))
}

/// Where the code sets the size of a style: the size, the function that turns it into pixels, and the style.
fn sizes(code: &[Instruction]) -> Vec<(u8, usize, usize)> {
    let sizes =
        code.iter().enumerate().filter(|(_, i)| i.code() == Code::Mov_r8_imm8 && i.op0_register() == Register::CL);
    let read = |(index, size): (usize, &Instruction)| {
        let mut calls = code[index..].iter().take(24).filter_map(call);
        Some((size.immediate8(), calls.next()?, calls.next()?))
    };
    sizes.filter_map(read).collect()
}

/// The fields of an element that a style changes.
fn fields(image: &Image, style: usize) -> Option<BTreeSet<u64>> {
    let is_field = |i: &&Instruction| {
        i.op0_kind() == OpKind::Memory && i.memory_base() == Register::RAX && i.memory_displacement64() != 0
    };
    Some(function(image, style)?.iter().filter(is_field).map(Instruction::memory_displacement64).collect())
}

/// Which part of the theme is in `edx` at the end of this code.
fn color(code: &[Instruction]) -> Option<usize> {
    let mut register = Register::EDX;
    for instruction in code.iter().rev() {
        if instruction.mnemonic() != Mnemonic::Mov || instruction.op0_register() != register {
            continue;
        }
        if instruction.op1_kind() == OpKind::Memory {
            return Some(instruction.memory_displacement64() as usize);
        }
        register = instruction.op1_register();
    }
    None
}

fn numbers(code: &[Instruction]) -> impl Iterator<Item = u64> {
    code.iter().filter(|i| i.code() == Code::Mov_r64_imm64).map(|i| i.immediate64())
}

/// The Developer page has a normal switch with a description. This finds what makes the element for that description.
pub fn find_description(image: &Image, page: &[Instruction]) -> Option<usize> {
    let switch = page[position(image, page, "set-application-test-mode")?..].iter().find_map(call)?;
    let code = function(image, switch)?;
    let is_style = |i: &Instruction| i.op0_register() == Register::CX && i.immediate(1) == u64::from(DESCRIPTION_STYLE);
    let is_color =
        |i: &Instruction| i.op0_register() == Register::EDX && i.immediate(1) == u64::from(DESCRIPTION_COLOR);
    let index = code.windows(2).position(|pair| {
        let has_numbers = pair[0].code() == Code::Mov_r16_imm16 && pair[1].code() == Code::Mov_r32_imm32;
        has_numbers && is_style(&pair[0]) && is_color(&pair[1])
    })?;
    code[index..].iter().take(3).find_map(call)
}

pub fn find_cards(image: &Image, app: usize, page: usize) -> Option<Cards> {
    let app = function(image, app)?;
    let app = &app[position(image, &app, APP)?..];
    let sizes = sizes(app);
    let &[(16, space, _), (2, corner_size, corners), ..] = &sizes[..] else { return None };
    let (padding_x, padding_y) = sizes.windows(2).find_map(|part| match *part {
        [(16, a, x), (4, b, y)] if a == space && b == space => Some((x, y)),
        _ => None,
    })?;
    let (x, y) = (fields(image, padding_x)?, fields(image, padding_y)?);
    if x.len() != 2 || y.len() != 2 || !x.is_disjoint(&y) || fields(image, corners)?.len() != 8 {
        return None;
    }
    // The style between them hides what is outside of the card
    let after_corners = app.iter().position(|i| call(i) == Some(corners))? + 1;
    let mut calls = (after_corners..app.len()).filter_map(|index| Some((index, call(&app[index])?)));
    let (set_background, background) = calls.nth(1)?;
    let color = color(&app[..set_background]).filter(|color| (4..0x2000).contains(color) && color.is_multiple_of(4))?;

    let page = function(image, page)?;
    // The box around the search box is a new element that only gets some space before its name
    let before: Vec<usize> = page[..position(image, &page, SEARCH_PARENT)?].iter().filter_map(call).collect();
    let &[.., element, box_space, _] = &before[..] else { return None };
    if box_space != space {
        return None;
    }
    let uses: Vec<usize> = (0..page.len())
        .filter(|&index| {
            loaded(&page[index]).and_then(|at| image.constant(at, SEARCH.len())) == Some(SEARCH.as_bytes())
                && page[index..].iter().take(4).any(|i| {
                    i.op0_register() == Register::R8D
                        && i.op1_kind() == OpKind::Immediate32
                        && i.immediate32() as usize == SEARCH.len()
                })
        })
        .collect();
    let &[_, start, end] = &uses[..] else { return None };
    let steps: Vec<usize> = page[start..end].iter().filter_map(call).collect();
    let &[search_box, _placeholder, _label, on_clear, finish] = &steps[..] else { return None };
    let message = numbers(&page[start..end]).find(|number| number >> 63 == 1)?;

    // Typing has to send the same message. The search box starts with a closure for that, without anything in it.
    let make_input = function(image, search_box)?.iter().find_map(call)?;
    let sends = |table: usize| {
        let word = |index: usize| image.word(table + index * 8);
        let send = word(5)?.checked_sub(image.base()?)?;
        let is_closure = [word(0), word(1), word(2)] == [Some(0), Some(0), Some(1)];
        let code = crate::locate::decode(send, image.code(send, 40)?);
        Some(is_closure && numbers(&code).any(|number| number == message))
    };
    let mut tables = function(image, make_input)?.into_iter().filter_map(|i| loaded(&i));
    let size = function(image, on_clear)?
        .iter()
        .filter(|i| i.op0_register() == Register::R8D && i.op1_kind() == OpKind::Immediate32)
        .map(Instruction::immediate32)
        .max()?;
    if !tables.any(|table| sends(table) == Some(true)) || size as usize > SEARCH_BOX_SIZE {
        return None;
    }

    let nothing_found = &page[position(image, &page, NOTHING_FOUND)?..];
    let text = nothing_found.iter().filter_map(call).nth(1)?;
    Some(Cards {
        element,
        space,
        corner_size,
        padding_x,
        padding_y,
        corners,
        background,
        color,
        text,
        search_box,
        on_clear,
        finish,
        message,
    })
}
