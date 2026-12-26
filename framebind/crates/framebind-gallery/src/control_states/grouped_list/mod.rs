//! The grouped list in the states the design's sheet draws: a row at rest, one that can be
//! selected, a plain one, a disabled one, and a switch row in a section of its own. A press and
//! the keyboard focus show while you press a row or Tab to it.

use framebind_core::{View, signal};
use framebind_widgets::{
    ColorRole, SPACE, caption, card, icons, list_row, list_section, switch_row,
};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The card: a section of four rows and a section with a switch row.
pub(super) fn grouped_list_card() -> impl View {
    let taps = signal(0_u32);
    let chosen = signal(false);
    let no = signal(false);
    let reduce = signal(false);
    card((
        card_header("Grouped list", "tap a row, or Tab and Enter"),
        list_section(
            "States",
            vec![
                list_row("Rest")
                    .subtitle("Tile, subtitle, value, chevron")
                    .value(move || taps.get().to_string())
                    .chevron()
                    .icon_tile(icons::LIST, ColorRole::TileOrange)
                    .on_tap(move || taps.set(taps.get_untracked() + 1)),
                list_row("Selectable")
                    .subtitle("A tap chooses it")
                    .icon_tile(icons::STAR, ColorRole::TilePurple)
                    .selected(move || chosen.get())
                    .on_tap(move || chosen.set(!chosen.get_untracked())),
                list_row("Plain text").subtitle("No tap, no focus stop"),
                list_row("Disabled")
                    .subtitle("Faint text, no tap")
                    .icon_tile(icons::SETTINGS, ColorRole::TileGreen)
                    .enabled(no)
                    .on_tap(|| {}),
            ],
        )
        .count("4"),
        list_section(
            "With a switch",
            (
                switch_row("Reduce motion")
                    .subtitle("Shorter, simpler transitions")
                    .toggled(move || reduce.get())
                    .on_change(move |on| reduce.set(on)),
                list_row("Theme").value("System").chevron().on_tap(|| {}),
            ),
        ),
        caption("A press fills the row; Tab shows the focus ring."),
    ))
    .gap(SPACE.s)
}
