//! The Desktop page's first card: widgets the gallery already has, as a desktop app uses them. A
//! list of notes whose rows a click chooses, a row of filter chips, a slider and a one-line field,
//! for trying each with the mouse, the trackpad and the keys.

use framebind_core::{EditBuffer, View, signal};
use framebind_widgets::{SPACE, card, chip, chip_row, list_row, list_section, slider, text_field};

use super::Card;

/// The card's entry in the page's list.
pub(super) const CARD: Card = Card {
    title: "Existing widgets",
    hint: "the pointer, the wheel and the keys",
    body: body_boxed,
};

/// The rows of the card's list.
const NOTES: [&str; 4] = ["Groceries", "Travel plans", "Recipes", "Book list"];

/// The names of the card's filter chips.
pub(crate) const CHIPS: [&str; 3] = ["All", "Pinned", "Shared"];

fn body_boxed() -> Box<dyn View> {
    Box::new(body())
}

/// The card's body: the list, the chips, the slider and the field.
fn body() -> impl View {
    let chosen_note = signal(0_usize);
    let chosen_chip = signal(0_usize);
    let volume = signal(0.5_f32);
    let title = signal(EditBuffer::new(""));
    let rows: Vec<_> = NOTES
        .iter()
        .enumerate()
        .map(|(index, note)| {
            list_row(*note)
                .selected(move || chosen_note.get() == index)
                .on_tap(move || chosen_note.set(index))
        })
        .collect();
    let chips: Vec<_> = CHIPS
        .iter()
        .enumerate()
        .map(|(index, name)| {
            chip(*name)
                .selected(move || chosen_chip.get() == index)
                .on_tap(move || chosen_chip.set(index))
        })
        .collect();
    card((
        list_section("Notes", rows),
        chip_row(chips).label("Filter"),
        slider("Volume")
            .value(move || volume.get())
            .on_change(move |v| volume.set(v)),
        text_field(title).placeholder("Note title"),
    ))
    .gap(SPACE.s)
}
