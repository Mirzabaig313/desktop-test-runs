//! The chips: a row that chooses one of four, and one chip in each state.

use framebind_core::{View, signal};
use framebind_widgets::{SPACE, caption, card, chip, chip_row, icons, row};

use crate::card_header;

#[cfg(test)]
mod tests;

const FILTERS: [&str; 4] = ["All", "Today", "Starred", "Archived"];

pub(super) fn chip_card() -> impl View {
    let choice = signal(0_usize);
    let off = signal(false);
    let chips: Vec<_> = FILTERS
        .iter()
        .enumerate()
        .map(|(index, name)| {
            chip(*name)
                .selected(move || choice.get() == index)
                .on_tap(move || choice.set(index))
        })
        .collect();
    card((
        card_header("Chips", "one choice of four"),
        chip_row(chips).label("Filter"),
        caption("Rest, chosen, with an icon, disabled"),
        row((
            chip("Rest").on_tap(|| {}),
            chip("Chosen").selected(|| true).on_tap(|| {}),
            chip("Favourites")
                .icon(icons::STAR)
                .selected(|| true)
                .on_tap(|| {}),
            chip("Disabled").enabled(off).on_tap(|| {}),
        ))
        .gap(SPACE.s)
        .wrap(),
    ))
    .gap(SPACE.s)
}
