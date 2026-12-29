/*
 * Vencord, a Discord client mod
 * Copyright (c) 2026 Vendicated and contributors
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

//! The cards and the search box on the settings page, made with Discord's own functions.

use std::{cell::RefCell, mem::transmute};

use super::{Page, Pointer, Received, Text, children, find_cards::Cards};
use crate::memory::{RawVec, allocate};

const SEARCH_ID: &str = "Vencord_search";
/// More than Discord's search box needs, which is checked when finding it
pub const SEARCH_BOX_SIZE: usize = 0x1000;

/// Discord's steps are 1 pixel, unless the user made everything larger or smaller.
const PADDING_X: u8 = 16;
const PADDING_Y: u8 = 8;
/// The same as for the cards of authorized apps
const CORNERS: u8 = 2;
const TEXT_STYLE: u8 = 3;

type Style = unsafe extern "C-unwind" fn(Pointer, f32) -> Pointer;
type ToPixels = unsafe extern "C-unwind" fn(u8) -> f32;

#[repr(C, align(16))]
struct SearchBox([u8; SEARCH_BOX_SIZE]);

impl SearchBox {
    const EMPTY: Self = Self([0; SEARCH_BOX_SIZE]);
}

/// What the search box sends: a number that says what kind of message it is, and the new text.
#[repr(C)]
pub struct SearchMessage {
    pub kind: u64,
    pub text: RawVec,
    pub unused: [usize; 6],
}

/// The same with the numbers of owners before it
#[repr(C)]
pub struct SharedMessage {
    pub owners: [usize; 2],
    pub message: SearchMessage,
}

thread_local! {
    static QUERY: RefCell<String> = const { RefCell::new(String::new()) };
}

pub fn clear_query() {
    QUERY.with_borrow_mut(String::clear);
}

/// Whether a plugin with these texts should be on the page. Every word has to be in one of them.
pub fn is_found(texts: &[&str]) -> bool {
    QUERY.with_borrow(|query| {
        let texts: Vec<String> = texts.iter().map(|text| text.to_lowercase()).collect();
        query.to_lowercase().split_whitespace().all(|word| texts.iter().any(|text| text.contains(word)))
    })
}

/// Reads what the user typed, or returns `false` if this message is about something else.
pub fn receive_query(cards: &Cards, received: &Received) -> bool {
    if unsafe { (*received.table).size } != size_of::<SearchMessage>() {
        return false;
    }
    let message = unsafe { &(*received.message.cast::<SharedMessage>()).message };
    if message.kind != cards.message {
        return false;
    }
    let text = match message.text.length {
        0 => String::new(),
        length => {
            String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(message.text.data, length) }).into_owned()
        }
    };
    QUERY.set(text);
    true
}

impl Cards {
    /// Puts elements in a card.
    pub(super) fn make_card(&self, page: &Page, elements: &[Pointer], theme: Pointer) -> Option<Pointer> {
        let size = size_of_val(elements);
        let data = allocate(size)?;
        unsafe {
            data.cast::<Pointer>().copy_from_nonoverlapping(elements.as_ptr(), elements.len());
            let mut list = RawVec { capacity: elements.len(), data, length: elements.len() };

            let element: unsafe extern "C-unwind" fn() -> Pointer = transmute(page.base + self.element);
            let style = |offset: usize| -> Style { transmute(page.base + offset) };
            let to_pixels = |offset: usize| -> ToPixels { transmute(page.base + offset) };
            let background: unsafe extern "C-unwind" fn(Pointer, u32) -> Pointer =
                transmute(page.base + self.background);
            let space = to_pixels(self.space);

            let card = style(self.padding_x)(element(), space(PADDING_X));
            let card = style(self.padding_y)(card, space(PADDING_Y));
            let card = style(self.corners)(card, to_pixels(self.corner_size)(CORNERS));
            let card = background(card, theme.byte_add(self.color).cast::<u32>().read());
            Some(children()(card, &mut list))
        }
    }

    /// Makes the search box. Discord keeps the cursor and the selection, but not the text.
    pub(super) fn make_search_box(&self, page: &Page, theme: Pointer) -> Option<Pointer> {
        let new: unsafe extern "C-unwind" fn(*mut SearchBox, *const u8, usize, *mut RawVec) -> *mut SearchBox =
            unsafe { transmute(page.base + self.search_box) };
        let on_clear: unsafe extern "C-unwind" fn(
            *mut SearchBox,
            *mut SearchBox,
            *mut SearchMessage,
        ) -> *mut SearchBox = unsafe { transmute(page.base + self.on_clear) };
        let finish: unsafe extern "C-unwind" fn(*mut SearchBox, Pointer) -> Pointer =
            unsafe { transmute(page.base + self.finish) };

        let mut value = QUERY.with_borrow(|query| RawVec::from_text(query))?;
        let mut message = SearchMessage { kind: self.message, text: RawVec::from_text("")?, unused: [0; 6] };
        let (mut first, mut second) = (SearchBox::EMPTY, SearchBox::EMPTY);
        // Each function takes over what it gets
        unsafe {
            new(&mut first, SEARCH_ID.as_ptr(), SEARCH_ID.len(), &mut value);
            on_clear(&mut second, &mut first, &mut message);
            Some(finish(&mut second, theme))
        }
    }

    pub(super) fn make_text(&self, page: &Page, text: &'static str, theme: Pointer) -> Pointer {
        let make: unsafe extern "C-unwind" fn(*mut Text, *mut Text, u8, Pointer) -> Pointer =
            unsafe { transmute(page.base + self.text) };
        let (mut text, mut none) = (Text::new(text), Text::NONE);
        unsafe { make(&mut text, &mut none, TEXT_STYLE, theme) }
    }
}
