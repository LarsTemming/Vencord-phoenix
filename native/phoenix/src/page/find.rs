/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! Finds the functions that the settings page needs. They start at functions that are known by their text, and follow the
//! calls in those. Anything unexpected on the way means that Discord changed, and then there is no page.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use memchr::memmem;

use super::{DEVELOPER, PAGE};
use crate::locate::{Image, Program};

/// Offsets from the start of the loaded program.
#[derive(Debug)]
pub struct Found {
    /// `fn(out, page) -> out`, the name of a page
    pub label: usize,
    /// `fn(out, pages) -> out`, which pages of a category the user can see
    pub filter: usize,
    /// `fn(out, category) -> out`, the name of a category
    pub header: usize,
    /// The category for Discord's staff, and its list of pages
    pub category: usize,
    pub category_pages: usize,
    /// `fn(settings, page, context, app) -> view`, and where it returns to when Discord wants the open page
    pub view: usize,
    pub open_view: usize,
    /// `fn(state, context) -> element`, makes the Developer page
    pub build: usize,
    /// Makes the row for Developer Mode
    pub row: usize,
    /// Makes any switch with a title and a description
    pub switch: usize,
    /// `fn(search, id, id length, row, _, _) -> row`, adds space and hides rows that a search doesn't find
    pub wrap: usize,
    /// `fn(element, rows) -> element`, and where the Developer page continues after calling it
    pub children: usize,
    pub after_children: usize,
    pub drop_element: usize,
    /// `fn(closure, message, window, app)`, gets what the user does on the Developer page
    pub receive: usize,
    /// `fn(app, id, generation)`, draws a view again
    pub notify: usize,
}

/// Code of the two functions that make a row, without addresses. The loader passes the same structures to `switch`.
const ROW_CODE: [u64; 2] = [0xd6f2_dad5_7694_92bb, 0xc0f5_bf61_8302_344b];

const TABLE_ENTRY: usize = 0x40;

fn decode(start: usize, code: &[u8]) -> Vec<Instruction> {
    Decoder::with_ip(64, code, start as u64, DecoderOptions::NONE).into_iter().collect()
}

fn function(image: &Image, start: usize) -> Option<Vec<Instruction>> {
    Some(decode(start, image.function(start)?))
}

fn call(instruction: &Instruction) -> Option<usize> {
    (instruction.code() == Code::Call_rel32_64).then(|| instruction.near_branch_target() as usize)
}

/// The address that a `lea` loads.
fn loaded(instruction: &Instruction) -> Option<usize> {
    (instruction.mnemonic() == Mnemonic::Lea && instruction.is_ip_rel_memory_operand())
        .then(|| instruction.ip_rel_memory_address() as usize)
}

fn next_call(code: &[Instruction]) -> Option<usize> {
    code.iter().find_map(call)
}

/// FNV-1a of the code, leaving out the addresses that change with every build.
fn fingerprint(image: &Image, start: usize) -> Option<u64> {
    let bytes = image.function(start)?;
    let mut decoder = Decoder::with_ip(64, bytes, start as u64, DecoderOptions::NONE);
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    while decoder.can_decode() {
        let position = decoder.position();
        let instruction = decoder.decode();
        let offsets = decoder.get_constant_offsets(&instruction);
        let has_address = instruction.is_ip_rel_memory_operand() || call(&instruction).is_some();
        for (index, &byte) in bytes[position..position + instruction.len()].iter().enumerate() {
            let is_address = has_address
                && ((offsets.has_displacement()
                    && (0..4).contains(&index.wrapping_sub(offsets.displacement_offset())))
                    || (offsets.has_immediate() && (0..4).contains(&index.wrapping_sub(offsets.immediate_offset()))));
            hash = (hash ^ u64::from(if is_address { 0 } else { byte })).wrapping_mul(0x0100_0000_01b3);
        }
    }
    Some(hash)
}

/// Whether a page in the jump table of `label` has this name.
fn page_has_name(image: &Image, label: &[Instruction], page: u8, name: &str) -> Option<bool> {
    let table = label.iter().find_map(loaded)?;
    let entry = image.constant(table + usize::from(page) * 4, 4)?;
    let target = table.checked_add_signed(i32::from_le_bytes(entry.try_into().ok()?) as isize)?;
    let mut code = label.iter().skip_while(|instruction| instruction.ip() as usize != target).take(8);
    let text = code.find_map(loaded)?;
    let has_length = code.any(|instruction| {
        matches!(instruction.op1_kind(), OpKind::Immediate32to64 | OpKind::Immediate32)
            && instruction.immediate(1) == name.len() as u64
    });
    Some(has_length && image.constant(text, name.len())? == name.as_bytes())
}

/// The entries for the staff category in tables of categories, and the starts of those tables.
fn categories(image: &Image) -> Option<Vec<(usize, usize, usize)>> {
    const KEY: &str = "USER_SETTINGS_STAFF_ONLY_SECTION";
    let base = image.base()?;
    let pages = |entry: usize| -> Option<(usize, usize)> {
        let (key, key_length) = (image.word(entry + 8)?.checked_sub(base)?, image.word(entry + 16)?);
        let is_entry = image.word(entry)? <= 1 && key_length < 64 && image.constant(key, key_length)?.is_ascii();
        let (pages, count) = (image.word(entry + 48)?.checked_sub(base)?, image.word(entry + 56)?);
        (is_entry && (1..32).contains(&count) && image.constant(pages, count)?.iter().all(|&page| page < 64))
            .then_some((pages, count))
    };

    let mut found = Vec::new();
    for key in image.find_constant(KEY.as_bytes())? {
        for pointer in image.find_constant(&(base + key).to_le_bytes())? {
            let entry = pointer - 8;
            let Some((staff_pages, _)) = pages(entry) else { continue };
            let mut table = entry;
            while pages(table - TABLE_ENTRY).is_some() {
                table -= TABLE_ENTRY;
            }
            found.push((table, entry, staff_pages));
        }
    }
    Some(found)
}

/// The function that is passed the number of the open page right before one that the sidebar uses for every page.
fn find_view(
    image: &Image,
    candidates: &BTreeSet<usize>,
    sidebar: usize,
    callees: &BTreeSet<usize>,
) -> Option<(usize, usize)> {
    let mut views = BTreeSet::new();
    for &start in candidates {
        let Some(code) = image.function(start).filter(|code| start != sidebar && code.len() < 400) else { continue };
        let code = decode(start, code);
        let Some(load) = code.iter().position(|instruction| {
            instruction.code() == Code::Mov_r8_rm8
                && instruction.op1_kind() == OpKind::Memory
                && instruction.memory_displacement64() >= 0x200
        }) else {
            continue;
        };

        let page = code[load].op0_register().full_register32();
        let with_page: Vec<(usize, usize)> = code[load..]
            .split_inclusive(|instruction| call(instruction).is_some())
            .filter(|part| {
                part.iter().any(|i| {
                    i.mnemonic() == Mnemonic::Mov && i.op0_register() == Register::EDX && i.op1_register() == page
                })
            })
            .filter_map(|part| Some((next_call(part)?, part.last()?.next_ip() as usize)))
            .collect();
        if let [view, (other, _)] = with_page[..]
            && callees.contains(&other)
            && !callees.contains(&view.0)
        {
            views.insert(view);
        }
    }
    (views.len() == 1).then(|| views.first().copied())?
}

struct Rows {
    row: usize,
    switch: usize,
    wrap: usize,
    children: usize,
    after_children: usize,
    drop_element: usize,
    message_type: usize,
}

fn find_rows(image: &Image, build: &[Instruction], devmode: &[usize]) -> Option<Rows> {
    let loads = |targets: &dyn Fn(usize) -> bool| build.iter().position(|i| loaded(i).is_some_and(targets));

    let row_code = &build[loads(&|text| devmode.contains(&text))?..];
    let row = next_call(row_code)?;

    let is_row_id = |i: &Instruction| {
        loaded(i).and_then(|text| image.constant(text, 14)).is_some_and(|text| text == b"developer_mode")
    };
    let wrap = next_call(&row_code[row_code.iter().position(is_row_id)?..])?;

    let rows = build.windows(2).position(|part| {
        loaded(&part[0]).and_then(|text| image.constant(text, 4)).is_some_and(|text| text == b"rows")
            && part[1].op0_register() == Register::R8D
            && part[1].immediate(1) == 4
    })?;
    let vector = build[rows..].iter().position(|i| {
        i.code() == Code::Mov_rm64_r64 && i.memory_base() == Register::RDX && i.memory_displacement64() == 16
    })?;
    let children = build[rows + vector..].iter().find(|i| call(i).is_some())?;
    let after_children = children.next_ip() as usize;
    let children = call(children)?;

    // It drops the list after taking everything out of it
    let drop_list = function(image, children)?.iter().rev().find_map(call)?;
    let drop_items = next_call(&function(image, drop_list)?)?;
    let drop_element = next_call(&function(image, drop_items)?)?;
    // mov rcx, [rcx]; jmp
    if image.code(drop_element, 4)? != [0x48, 0x8b, 0x09, 0xe9] {
        return None;
    }

    let row_parts = function(image, row)?;
    let make = next_call(&row_parts)?;
    if [fingerprint(image, row)?, fingerprint(image, make)?] != ROW_CODE {
        return None;
    }
    let make = function(image, make)?;
    let make_message = function(image, next_call(&make)?)?;
    let vtable = make_message.iter().find_map(loaded)?;
    let type_id = image.word(vtable + 24)?.checked_sub(image.base()?)?;
    let type_id = decode(type_id, image.code(type_id, 32)?);
    let message_type = type_id.iter().find(|i| i.is_ip_rel_memory_operand())?.ip_rel_memory_address() as usize;

    Some(Rows {
        row,
        switch: make.iter().rev().find_map(call)?,
        wrap,
        children,
        after_children,
        drop_element,
        message_type,
    })
}

/// The closure that gets messages has a table with its functions. It keeps a view (32 bytes) and one more pointer.
fn find_receiver(image: &Image, users: &BTreeSet<usize>) -> Option<usize> {
    let base = image.base()?;
    let mut receivers = BTreeSet::new();
    for &function in users {
        for pointer in image.find_constant(&(base + function).to_le_bytes())? {
            let word = |index: usize| image.word(pointer - 40 + index * 8);
            let by_value = word(3).and_then(|once| once.checked_sub(base));
            if word(1) == Some(40) && word(2) == Some(8) && by_value.is_some_and(|once| users.contains(&once)) {
                receivers.insert(function);
            }
        }
    }
    (receivers.len() == 1).then(|| receivers.first().copied())?
}

/// A context has the app, the view's number and its generation, which almost only `notify` gets like this.
fn find_notify(image: &Image) -> Option<usize> {
    // mov rcx, [rsi]; mov edx, [rsi + 8]; mov r8d, [rsi + 12]
    const ARGUMENTS: [u8; 10] = [0x48, 0x8b, 0x0e, 0x8b, 0x56, 0x08, 0x44, 0x8b, 0x46, 0x0c];
    let (start, code) = image.all_code()?;
    let mut targets = BTreeMap::<usize, usize>::new();
    for offset in memmem::find_iter(code, &ARGUMENTS) {
        let address = start + offset + ARGUMENTS.len();
        let next = decode(address, image.code(address, 40)?);
        let target = next.iter().take(8).find_map(|instruction| {
            (instruction.code() == Code::Jmp_rel32_64)
                .then(|| instruction.near_branch_target() as usize)
                .or_else(|| call(instruction))
        });
        *targets.entry(target.unwrap_or(0)).or_default() += 1;
    }
    let total: usize = targets.values().sum();
    let (&notify, &count) = targets.iter().max_by_key(|(_, count)| **count)?;
    (notify != 0 && count > 100 && count * 10 > total * 9).then_some(notify)
}

fn only(functions: BTreeSet<usize>) -> Option<usize> {
    (functions.len() == 1).then(|| functions.first().copied())?
}

fn search(image: &Image) -> Result<Found, &'static str> {
    let text = |text: &str| image.find_constant(text.as_bytes()).unwrap_or_default();
    let names = [text("Phoenix Dev"), text("Registered Games")];
    let (devmode, developer_page, card) = (text("set-devmode"), text("developer-page"), text("us-profile-card-list"));
    let categories = categories(image).filter(|found| !found.is_empty()).ok_or("the categories")?;

    let mut targets: Vec<usize> = categories.iter().map(|category| category.0).collect();
    for texts in [&names[0], &names[1], &devmode, &developer_page, &card] {
        targets.extend(texts);
    }
    let mut users = BTreeMap::<usize, BTreeSet<usize>>::new();
    for address in image.references(&targets).ok_or("the code")? {
        let distance = image.code(address, 4).and_then(|bytes| bytes.try_into().ok()).map(i32::from_le_bytes);
        if let (Some(distance), Some(user)) = (distance, image.function_start(address)) {
            users.entry(user).or_default().insert((address + 4).wrapping_add_signed(distance as isize));
        }
    }
    let using = |texts: &[&Vec<usize>]| {
        let uses = |used: &BTreeSet<usize>, text: &Vec<usize>| text.iter().any(|address| used.contains(address));
        only(
            users.iter().filter(|(_, used)| texts.iter().all(|text| uses(used, text))).map(|(&user, _)| user).collect(),
        )
    };

    let label = using(&[&names[0], &names[1]]).ok_or("the names of pages")?;
    let label_code = function(image, label).ok_or("the names of pages")?;
    for (page, name) in [(PAGE, "Phoenix Dev"), (DEVELOPER, "Developer")] {
        if page_has_name(image, &label_code, page, name) != Some(true) {
            return Err("the numbers of pages");
        }
    }

    let tables: Vec<usize> = categories.iter().map(|category| category.0).collect();
    let sidebar = using(&[&tables, &card]).ok_or("the sidebar")?;
    let sidebar_code = function(image, sidebar).ok_or("the sidebar")?;
    let &(table, category, category_pages) =
        categories.iter().find(|category| users[&sidebar].contains(&category.0)).ok_or("the sidebar")?;
    let uses: Vec<usize> = (0..sidebar_code.len()).filter(|&i| loaded(&sidebar_code[i]) == Some(table)).collect();
    let [first, second] = uses[..] else { return Err("the sidebar") };
    let filter = next_call(&sidebar_code[first..]).ok_or("the sidebar")?;
    let header = next_call(&sidebar_code[second..]).ok_or("the sidebar")?;

    let build = using(&[&devmode, &developer_page]).ok_or("the Developer page")?;
    let build_code = function(image, build).ok_or("the Developer page")?;
    let rows = find_rows(image, &build_code, &devmode).ok_or("rows")?;

    let gets_page =
        |part: &&[Instruction]| part.iter().any(|i| i.code() == Code::Mov_r8_rm8 && i.op0_register() == Register::DL);
    let parts = sidebar_code.split_inclusive(|instruction| call(instruction).is_some());
    let callees: BTreeSet<usize> = parts.filter(gets_page).filter_map(next_call).collect();
    let message_types = image
        .constant(rows.message_type, 16)
        .and_then(|bytes| image.find_constant(bytes))
        .ok_or("the messages of the page")?;
    let targets: Vec<usize> = callees.iter().chain(&message_types).copied().collect();
    let (mut candidates, mut casts) = (BTreeSet::new(), BTreeSet::new());
    for address in image.references(&targets).ok_or("the code")? {
        let Some(user) = image.function_start(address) else { continue };
        let is_call = image.code(address - 1, 1) == Some(&[0xe8]);
        // The function that returns the type is as short as this, but belongs to the one before it
        let is_cast = image.function(user).is_some_and(|code| (64..200).contains(&code.len()));
        if is_call {
            candidates.insert(user);
        } else if is_cast {
            casts.insert(user);
        }
    }
    let (view, open_view) = find_view(image, &candidates, sidebar, &callees).ok_or("the view of a page")?;

    let casts: Vec<usize> = casts.into_iter().collect();
    let receivers = image.references(&casts).ok_or("the code")?;
    let receivers = receivers.into_iter().filter_map(|address| image.function_start(address)).collect();
    let receive = find_receiver(image, &receivers).ok_or("the messages of the page")?;
    let notify = find_notify(image).ok_or("how to draw a page again")?;

    Ok(Found {
        label,
        filter,
        header,
        category,
        category_pages,
        view,
        open_view,
        build,
        row: rows.row,
        switch: rows.switch,
        wrap: rows.wrap,
        children: rows.children,
        after_children: rows.after_children,
        drop_element: rows.drop_element,
        receive,
        notify,
    })
}

pub fn find(program: &Path) -> Result<Found, String> {
    Program::open(program)?
        .find(|image| Some(search(image)))?
        .map_err(|what| format!("{what} changed in this version of Discord"))
}
