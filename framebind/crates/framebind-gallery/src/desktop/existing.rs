//! A list, filter chips, a slider and a field, to try with a mouse, a trackpad and the keys.

use framebind_core::{EditBuffer, View, signal};
use framebind_widgets::{SPACE, card, chip, chip_row, list_row, list_section, slider, text_field};

use super::Card;

pub(super) const CARD: Card = Card {
    title: "Existing widgets",
    hint: "the pointer, the wheel and the keys",
    body,
};

const NOTES: [&str; 4] = ["Groceries", "Travel plans", "Recipes", "Book list"];

pub(crate) const CHIPS: [&str; 3] = ["All", "Pinned", "Shared"];

fn body() -> Box<dyn View> {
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
    Box::new(
        card((
            list_section("Notes", rows),
            chip_row(chips).label("Filter"),
            slider("Volume")
                .value(move || volume.get())
                .on_change(move |v| volume.set(v)),
            text_field(title).placeholder("Note title"),
        ))
        .gap(SPACE.s),
    )
}
