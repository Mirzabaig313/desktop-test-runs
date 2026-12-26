//! The radio group in the states it draws: none chosen, the second chosen, one radio disabled,
//! and the whole group disabled. A press, the pointer and the keyboard focus show while you press
//! a radio, hover it or Tab to the group; the arrow keys move inside it.

use framebind_core::{View, signal};
use framebind_widgets::{SPACE, caption, card, column, divider, radio, radio_group};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The card: four groups of three radios, each with its own choice.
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

/// What one group of the card shows.
struct Group {
    /// The group's name for accessibility services.
    name: &'static str,
    /// The caption above it.
    note: &'static str,
    labels: [&'static str; 3],
    /// The index chosen at the start.
    first: Option<usize>,
    /// The index of the radio that takes no input.
    disabled: Option<usize>,
    /// Whether the group takes input.
    enabled: bool,
}

/// One group that keeps its own choice, which a tap writes; it ignores taps while it is disabled,
/// and so does the one radio named by `disabled`.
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
