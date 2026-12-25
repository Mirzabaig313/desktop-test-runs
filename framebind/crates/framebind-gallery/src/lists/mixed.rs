//! The Mixed heights screen: a measured, keyed [`virtual_list`] of the 10,000 notes of
//! [`data`](super::data), each as tall as its text (a title and 0 to 3 sentences wrapped to the
//! width), and two buttons that move it through a [`ScrollHandle`]. The list estimates a note at
//! [`ESTIMATE_DP`] until the note is built and laid out; rows above the viewport that take a new
//! height shift the offset, so what is on screen stays where it is.
//!
//! One tree for both layouts, as the page that opens it. The note numbers run from 1, as the
//! fixtures do; row `index` is note `index + 1`.

use framebind_core::View;
use framebind_widgets::{
    ButtonVariant, ColorRole, SPACE, ScrollHandle, button, column, divider, row, text, virtual_list,
};

use super::data::{NOTES, note_body, note_sentences, note_title};
use crate::{Gallery, top_bar};

/// The Lists page's row for the screen, and the bar's title.
pub(super) const LABEL: &str = "Mixed heights";
/// The row's line under its label.
pub(super) const SUBTITLE: &str = "10,000 notes, 0 to 3 sentences each";

/// What a note not yet measured counts as, in dp: a title and one line of text between the
/// 16 dp paddings is about this tall, so most notes are close to it.
const ESTIMATE_DP: f32 = 72.0;
/// The note the first button jumps to.
const JUMP_NOTE: u32 = 5_000;
/// The weight of a note's title, as a list row's.
const TITLE_WEIGHT: u16 = 500;

/// The screen, in its own scope (the handle lives in it).
pub(super) fn screen(g: Gallery) -> impl View {
    let handle = ScrollHandle::new();
    column((top_bar(g, LABEL), controls(handle), notes(handle))).grow(1.0)
}

/// The two buttons. "Jump to 5,000" calls [`ScrollHandle::jump_to_row`]: the label says a jump,
/// and a jump over rows never measured is the case the list's anchor exists for (the note stays
/// at the top while the 4,999 above it are measured later). "Back to top" animates, so the
/// screen also shows the spring over a distance far past three viewports.
fn controls(handle: ScrollHandle) -> impl View {
    row((
        button("Jump to 5,000").on_tap(move || handle.jump_to_row(index_of(JUMP_NOTE))),
        button("Back to top")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || handle.animate_to(0.0)),
    ))
    .gap(SPACE.s)
    .padding_xy(SPACE.l, SPACE.s)
}

/// The list of notes, keyed by note number.
fn notes(handle: ScrollHandle) -> impl View {
    virtual_list(
        || NOTES as usize,
        ESTIMATE_DP,
        |index| note_row(number_of(index)),
    )
    .measured()
    .key(number_of)
    .handle(handle)
    .under_bars()
}

/// The number of the note at row `index`.
fn number_of(index: usize) -> u32 {
    u32::try_from(index).map_or(u32::MAX, |i| i.saturating_add(1))
}

/// The row of note number `note`.
fn index_of(note: u32) -> usize {
    note.saturating_sub(1) as usize
}

/// A note: its title over its sentences, 16 dp from the edges, and the separator under it. A
/// note with no sentence is the title alone.
fn note_row(note: u32) -> impl View {
    let mut lines: Vec<Box<dyn View>> = vec![Box::new(title(note))];
    if !note_sentences(note).is_empty() {
        lines.push(Box::new(body(note)));
    }
    column((column(lines).gap(SPACE.xs).padding(SPACE.l), divider()))
}

/// The title: body type at weight 500, in the text colour.
fn title(note: u32) -> impl View {
    text(move || note_title(note)).weight(TITLE_WEIGHT)
}

/// The sentences, one wrapped paragraph in the muted colour.
fn body(note: u32) -> impl View {
    text(move || note_body(note)).color(ColorRole::OnSurfaceMuted)
}
