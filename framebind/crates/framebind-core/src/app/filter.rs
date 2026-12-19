//! A text input's [edit filter](crate::EditFilter) on the paths that put the user's text into
//! the focused field: the keyboard's commit and composition, a typed character and a paste.
//! Each path has refused a read-only field before it comes here.
//!
//! The filter's `accept` is user code, so it runs with no tree, runtime or buffer borrow held
//! (the filter is shared out of the tree, the buffer read after), and before the buffer is
//! written: a filter that panics leaves the buffer as it was. The keyboard's own text is
//! filtered in place (`retain`, then `truncate`); a paste, which the app only borrows, is
//! copied only when a character is refused, into a `String` with room for all of it, so it
//! never grows, and the copy is wiped. A secret's text from the keyboard is wiped after use,
//! an unwind included, over its whole capacity.

use std::ops::Range;
use std::rc::Rc;

use framebind_text::EditBuffer;

use super::App;
use super::wipe::with_encoded;
use crate::element::{ElementId, wipe};
use crate::reactive::untrack;
use crate::text_input::{EditFilter, TextInputSlot};

/// The text of an insertion, wiped when it drops (an unwind included) if `wiped`.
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
    /// `id`'s edit filter, shared out of the tree.
    fn edit_filter(&self, id: ElementId) -> Option<Rc<EditFilter>> {
        self.tree.borrow().elements.get(id)?.edit_filter.clone()
    }

    /// The keyboard's commit of `text` into `input` (`compose`: its composition), through
    /// `id`'s filter. The text is wiped after when the field is a secret before the edit or
    /// its buffer is one after it, as before the filter. When the filter changed the
    /// text, the keyboard's idea of the field is wrong, so the next report restarts input
    /// rather than moving its selection: a selection report tells a keyboard nothing of the
    /// text, so the composition it keeps stays as it was, and a host may skip one sent during
    /// the keyboard's own call.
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
            // Read again here: the filter, the field's config or `secure_buffer` may have made
            // the buffer secret since.
            text.wiped |= b.is_secret();
        });
        if changed {
            self.ime.borrow_mut().restart = true;
        }
    }

    /// A typed character `c` into `input`, through `id`'s filter. A refused one, or one that
    /// does not fit, is an empty insertion, which replaces a selection all the same.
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

    /// Pastes `text` into `input` over its selection, through `id`'s filter
    /// ([`App::filter_outside_text`]).
    pub(super) fn paste_insert(&self, id: ElementId, input: &TextInputSlot, text: &str) {
        self.filter_outside_text(id, input, text, EditBuffer::selection, |kept| {
            self.insert_unless_nothing(input, kept);
        });
    }

    /// Text from outside the keyboard for `id`'s field `input`, through its filter, handed to
    /// `insert`: what a paste inserts over the selection, and the path for any other text that
    /// arrives for a field (a fill by field id, which replaces all of it). `replaced` gives the
    /// range of the buffer's text, in bytes, that the text replaces, which makes room within
    /// the limit. The caller's text goes as it is, or cut, unless the filter refuses one of its
    /// characters; then a copy without them goes, made with room for all of `text` so it never
    /// grows, and wiped once `insert` returns or unwinds. Nothing goes when the filter disposed
    /// the field's buffer.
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
        // Room for all of `text`, which the filtered copy never passes: it never reallocates,
        // which would free a block holding part of it unwiped.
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

    /// Whether `input`'s buffer is alive: the filter, which is user code, may have disposed
    /// it, and an edit of a dead buffer is dropped.
    fn is_alive(&self, input: &TextInputSlot) -> bool {
        let buffer = input.buffer;
        self.rt.enter(|| buffer.is_alive())
    }

    /// Inserts `text` over `input`'s selection, as a key or a paste does, unless it changes
    /// nothing: an empty insertion over an empty selection with nothing composing. A key or a
    /// paste the filter left nothing of then writes nothing, reports nothing to the keyboard
    /// and asks for no frame.
    fn insert_unless_nothing(&self, input: &TextInputSlot, text: &str) {
        let buffer = input.buffer;
        let untouched =
            || untrack(|| buffer.try_with(|b| b.selection().is_empty() && b.composing().is_none()));
        if text.is_empty() && self.rt.enter(untouched) == Some(true) {
            return;
        }
        self.keyboard_edit(input, |b| b.insert(text));
    }

    /// Filters `text`, the keyboard's insertion into `input`, in place: the characters the
    /// filter refuses out, then the end that does not fit. True when it changed `text`.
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

    /// How much of `text` fits `input`'s field within `filter`'s limit, in place of the range
    /// `replaced` gives. Nothing for a buffer that is gone.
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

/// What the keyboard's commit and composition replace: the composition, else the selection.
fn composition_or_selection(b: &EditBuffer) -> Range<usize> {
    b.composing().unwrap_or_else(|| b.selection())
}
