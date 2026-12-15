//! The avatar in a list's rows: at rest, selected by a tap, selected always, and alone with a label.
//! The avatar is not tappable: a row's tap selects it.

use framebind_core::{Align, View, signal};
use framebind_widgets::{SPACE, avatar, caption, card, list_row, list_section, row};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The card: a section of three rows with an avatar each, and a labelled avatar beside a caption.
pub(super) fn avatar_card() -> impl View {
    let chosen = signal(false);
    card((
        card_header("Avatar", "tap the first row"),
        list_section(
            "People",
            vec![
                list_row("Ana Brown")
                    .subtitle("Tap to select")
                    .leading(avatar("AB").selected(move || chosen.get()))
                    .selected(move || chosen.get())
                    .on_tap(move || chosen.set(!chosen.get_untracked())),
                list_row("Ben Cole")
                    .subtitle("At rest")
                    .leading(avatar("BC")),
                list_row("Cy Diaz")
                    .subtitle("Always selected")
                    .leading(avatar("CD").selected(|| true))
                    .selected(|| true),
            ],
        ),
        row((
            avatar("DE").label("Dana Evans, selected").selected(|| true),
            caption("A labelled avatar is an image for a screen reader."),
        ))
        .align(Align::Center)
        .gap(SPACE.m),
    ))
    .gap(SPACE.s)
}
