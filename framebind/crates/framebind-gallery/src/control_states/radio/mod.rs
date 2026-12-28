//! The radio group: none chosen, one chosen, one radio disabled, and the whole group disabled.

use framebind_core::{View, signal};
use framebind_widgets::{SPACE, caption, card, column, divider, radio, radio_group};

use crate::card_header;

#[cfg(test)]
mod tests;

pub(super) fn radio_card() -> impl View {
    card((
        card_header("Radio", "tap it, or Tab and the arrows"),
        group(Group {
            name: "Colour",
            note: "None chosen",
            labels: ["Red", "Green", "Blue"],
            first: None,
            disabled: None,
            enabled: true,
        }),
        divider(),
        group(Group {
            name: "Repeat",
            note: "The second chosen",
            labels: ["Daily", "Weekly", "Monthly"],
            first: Some(1),
            disabled: None,
            enabled: true,
        }),
        divider(),
        group(Group {
            name: "Travel by",
            note: "One radio disabled",
            labels: ["Walk", "Cycle", "Drive"],
            first: Some(0),
            disabled: Some(1),
            enabled: true,
        }),
        divider(),
        group(Group {
            name: "Size",
            note: "The whole group disabled",
            labels: ["Small", "Medium", "Large"],
            first: Some(1),
            disabled: None,
            enabled: false,
        }),
    ))
    .gap(SPACE.s)
}

struct Group {
    /// The group's name for screen readers.
    name: &'static str,
    note: &'static str,
    labels: [&'static str; 3],
    /// The index chosen at the start.
    first: Option<usize>,
    /// The index of the radio that takes no input.
    disabled: Option<usize>,
    enabled: bool,
}

fn group(shown: Group) -> impl View {
    let (choice, usable) = (signal(shown.first), signal(shown.enabled));
    let radios = shown.labels.into_iter().enumerate().map(|(index, label)| {
        let item = radio(label);
        if shown.disabled == Some(index) {
            item.enabled(signal(false))
        } else {
            item
        }
    });
    column((
        caption(shown.note),
        radio_group(radios)
            .selected(move || choice.get())
            .on_change(move |index| choice.set(Some(index)))
            .label(shown.name)
            .enabled(usable),
    ))
}
