//! A text input's [edit filter](crate::EditFilter), applied to what the user types, composes and
//! pastes.
//!
//! The filter is user code. It runs with no borrow held and before the buffer is written, so a
//! filter that panics leaves the buffer unchanged.
//!
//! Copies of the text never reallocate, which would free a block without wiping it, and are wiped
//! after use, on unwind too.

use std::ops::Range;
use std::rc::Rc;

use framebind_text::EditBuffer;

use super::App;
use super::wipe::with_encoded;
use crate::element::{ElementId, wipe};
use crate::reactive::untrack;
use crate::text_input::{EditFilter, TextInputSlot};

/// The text of an insertion. Wiped on drop if `wiped`.
struct Insertion {
    text: String,
    wiped: bool,
}

impl Drop for Insertion {
    fn drop(&mut self) {
        if self.wiped {
            wipe(&mut self.text);
        }
    }
}

impl App {
    fn edit_filter(&self, id: ElementId) -> Option<Rc<EditFilter>> {
        self.tree
            .borrow()
            .elements
            .get(id)?
            .rare
            .edit_filter
            .clone()
    }

    /// Commits `text` into `input`, or sets its composition with `compose`, through `id`'s filter.
    /// A secret's text is wiped afterwards.
    ///
    /// If the filter changed the text, the keyboard's idea of the field is wrong, and a selection
    /// report would not correct it. The next report then restarts the input.
    pub(super) fn keyboard_insert(
        &self,
        id: ElementId,
        input: &TextInputSlot,
        text: String,
        cursor: i32,
        compose: bool,
    ) {
        let mut text = Insertion {
            text,
            wiped: self.is_secret_input(input),
        };
        let changed = match self.edit_filter(id) {
            Some(filter) if !text.text.is_empty() => {
                self.filter_in_place(&filter, input, &mut text.text)
            }
            _ => false,
        };
        if !self.is_alive(input) {
            return;
        }
        self.keyboard_edit(input, |b| {
            if compose {
                b.set_composing_text(&text.text, cursor);
            } else {
                b.commit_text(&text.text, cursor);
            }
            // Read again: the filter or the config may have made the buffer secret since.
            text.wiped |= b.is_secret();
        });
        if changed {
            self.ime.borrow_mut().restart = true;
        }
    }

    /// Types `c` into `input` through `id`'s filter. A refused character still replaces the
    /// selection.
    pub(super) fn typed_insert(&self, id: ElementId, input: &TextInputSlot, c: char) {
        let filter = self.edit_filter(id);
        let accepted = filter
            .as_ref()
            .is_none_or(|f| self.rt.enter(|| untrack(|| f.accepts(c))));
        if !self.is_alive(input) {
            return;
        }
        with_encoded(c, |typed| {
            let keep = match &filter {
                Some(f) if accepted => self.fitting_len(f, input, typed, EditBuffer::selection),
                Some(_) => 0,
                None => typed.len(),
            };
            self.insert_unless_nothing(input, &typed[..keep]);
        });
    }

    /// Pastes `text` over `input`'s selection through `id`'s filter.
    pub(super) fn paste_insert(&self, id: ElementId, input: &TextInputSlot, text: &str) {
        self.filter_outside_text(id, input, text, EditBuffer::selection, |kept| {
            self.insert_unless_nothing(input, kept);
        });
    }

    /// Passes `text` from outside the keyboard (a paste or an autofill) through the filter of
    /// `id`'s field to `insert`. `replaced` gives the byte range of the buffer that the text
    /// replaces, which makes room within the limit.
    ///
    /// `insert` gets the caller's text, possibly cut, or a wiped copy when the filter refuses a
    /// character. It is not called when the filter disposed the field's buffer.
    pub(super) fn filter_outside_text(
        &self,
        id: ElementId,
        input: &TextInputSlot,
        text: &str,
        replaced: fn(&EditBuffer) -> Range<usize>,
        insert: impl FnOnce(&str),
    ) {
        let Some(filter) = self.edit_filter(id) else {
            insert(text);
            return;
        };
        let refused = filter.has_accept().then(|| {
            self.rt
                .enter(|| untrack(|| text.char_indices().find(|&(_, c)| !filter.accepts(c))))
        });
        if !self.is_alive(input) {
            return;
        }
        let Some((at, c)) = refused.flatten() else {
            let keep = self.fitting_len(&filter, input, text, replaced);
            insert(&text[..keep]);
            return;
        };
        // With room for all of `text`, so it never reallocates and frees an unwiped block.
        let mut copy = Insertion {
            text: String::with_capacity(text.len()),
            wiped: true,
        };
        copy.text.push_str(&text[..at]);
        let rest = &text[at + c.len_utf8()..];
        self.rt.enter(|| {
            untrack(|| {
                copy.text
                    .extend(rest.chars().filter(|&c| filter.accepts(c)));
            });
        });
        if !self.is_alive(input) {
            return;
        }
        let keep = self.fitting_len(&filter, input, &copy.text, replaced);
        copy.text.truncate(keep);
        insert(&copy.text);
    }

    /// Whether `input`'s buffer is alive. The filter may have disposed it.
    fn is_alive(&self, input: &TextInputSlot) -> bool {
        let buffer = input.buffer;
        self.rt.enter(|| buffer.is_alive())
    }

    /// Inserts `text` over `input`'s selection. Does nothing when that would change nothing, so a
    /// refused key asks for no frame.
    fn insert_unless_nothing(&self, input: &TextInputSlot, text: &str) {
        let buffer = input.buffer;
        let untouched =
            || untrack(|| buffer.try_with(|b| b.selection().is_empty() && b.composing().is_none()));
        if text.is_empty() && self.rt.enter(untouched) == Some(true) {
            return;
        }
        self.keyboard_edit(input, |b| b.insert(text));
    }

    /// Filters the keyboard's insertion into `input` in place. Returns whether `text` changed.
    fn filter_in_place(
        &self,
        filter: &EditFilter,
        input: &TextInputSlot,
        text: &mut String,
    ) -> bool {
        let len = text.len();
        if filter.has_accept() {
            self.rt
                .enter(|| untrack(|| text.retain(|c| filter.accepts(c))));
        }
        let keep = self.fitting_len(filter, input, text, composition_or_selection);
        text.truncate(keep);
        text.len() != len
    }

    /// How many bytes of `text` fit within `filter`'s limit in place of the range `replaced` gives.
    /// 0 for a buffer that is gone.
    fn fitting_len(
        &self,
        filter: &EditFilter,
        input: &TextInputSlot,
        text: &str,
        replaced: fn(&EditBuffer) -> Range<usize>,
    ) -> usize {
        let buffer = input.buffer;
        let fitting = |b: &EditBuffer| {
            let range = replaced(b);
            let all = b.text();
            filter.fitting_len(text, &all[..range.start], &all[range.end..])
        };
        self.rt
            .enter(|| untrack(|| buffer.try_with(fitting)))
            .unwrap_or(0)
    }
}

/// What the keyboard's commit and composition replace.
fn composition_or_selection(b: &EditBuffer) -> Range<usize> {
    b.composing().unwrap_or_else(|| b.selection())
}
