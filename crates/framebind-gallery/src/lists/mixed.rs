//! The Mixed heights screen: 10,000 notes in a measured [`virtual_list`], each as tall as its text,
//! and two buttons that move it through a [`ScrollHandle`].

use framebind_core::View;
use framebind_widgets::{
    ButtonVariant, ColorRole, SPACE, ScrollHandle, button, column, divider, row, text, virtual_list,
};

use super::data::{NOTES, note_body, note_sentences, note_title};
use super::number_of;
use crate::{Gallery, top_bar};

pub(super) const LABEL: &str = "Mixed heights";
pub(super) const SUBTITLE: &str = "10,000 notes, 0 to 3 sentences each";

/// The height in dp that a note counts as until it is measured: a title and one line of text.
const ESTIMATE_DP: f32 = 72.0;
const JUMP_NOTE: u32 = 5_000;
const TITLE_WEIGHT: u16 = 500;

pub(super) fn screen(g: Gallery) -> impl View {
    let handle = ScrollHandle::new();
    column((top_bar(g, LABEL), controls(handle), notes(handle))).grow(1.0)
}

/// The jump passes notes that were never measured, and the list keeps the target in place while
/// their heights become known.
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

fn index_of(note: u32) -> usize {
    note.saturating_sub(1) as usize
}

fn note_row(note: u32) -> impl View {
    let mut lines: Vec<Box<dyn View>> = vec![Box::new(title(note))];
    if !note_sentences(note).is_empty() {
        lines.push(Box::new(body(note)));
    }
    column((column(lines).gap(SPACE.xs).padding(SPACE.l), divider()))
}

fn title(note: u32) -> impl View {
    text(move || note_title(note)).weight(TITLE_WEIGHT)
}

fn body(note: u32) -> impl View {
    text(move || note_body(note)).color(ColorRole::OnSurfaceMuted)
}
