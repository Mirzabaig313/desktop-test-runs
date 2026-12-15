//! The chips' card: a row that chooses one of four, and one chip in each state the design
//! draws.

use framebind_core::{View, signal};
use framebind_widgets::{SPACE, caption, card, chip, chip_row, icons, row};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The names of the filter chips, as the List page shows them.
const FILTERS: [&str; 4] = ["All", "Today", "Starred", "Archived"];

/// The card: a row of four chips the reader can choose from, then a chip at rest, chosen, with
/// an icon and disabled. A pressed chip shows while a finger is on one.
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
