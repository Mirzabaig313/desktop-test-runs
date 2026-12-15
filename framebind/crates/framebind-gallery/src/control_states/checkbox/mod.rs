//! The checkbox in every state it draws: unchecked, checked and partly checked, disabled
//! unchecked and checked, and the box alone; then "All reminders" over three items, partly
//! checked while only some of them are, as an app uses the mixed state. A press, the pointer and
//! the keyboard focus show while you press a box, hover it or Tab to it.

use framebind_core::{Align, View, signal};
use framebind_widgets::{SPACE, caption, card, checkbox, column, divider, row};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The card: the six state rows, a divider, and the select-all group.
pub(super) fn checkbox_card() -> impl View {
    card((
        card_header("Checkbox", "tap it, or Tab and Space"),
        state("Unchecked", false, false, true),
        state("Checked", true, false, true),
        state("Partly checked", false, true, true),
        state("Disabled, unchecked", false, false, false),
        state("Disabled, checked", true, false, false),
        box_only(),
        divider(),
        reminders(),
    ))
    .gap(SPACE.s)
}

/// One checkbox named `label` that starts `on` or `mixed`. It keeps its own state, which a tap
/// turns to checked or unchecked, and ignores taps while `enabled` is false.
fn state(label: &'static str, on: bool, mixed: bool, enabled: bool) -> impl View {
    let (state, partly, usable) = (signal(on), signal(mixed), signal(enabled));
    checkbox(label)
        .toggled(move || state.get())
        .mixed(move || partly.get())
        .on_change(move |next| {
            state.set(next);
            partly.set(false);
        })
        .enabled(usable)
}

/// The box with no label drawn; "Box only" is its name for services, and the caption beside it
/// says what it is.
fn box_only() -> impl View {
    let state = signal(false);
    row((
        checkbox("Box only")
            .toggled(move || state.get())
            .on_change(move |next| state.set(next))
            .box_only(),
        caption("The box alone, named for services"),
    ))
    .align(Align::Center)
    .gap(SPACE.s)
}

/// "All reminders" over three items: checked when all are, partly checked when some are, and a
/// tap on it checks or clears all three.
fn reminders() -> impl View {
    let items = [signal(true), signal(false), signal(false)];
    let checked = move || items.iter().filter(|item| item.get()).count();
    let item = |label: &'static str, on: framebind_core::Signal<bool>| {
        checkbox(label)
            .toggled(move || on.get())
            .on_change(move |next| on.set(next))
    };
    column((
        checkbox("All reminders")
            .toggled(move || checked() == items.len())
            .mixed(move || (1..items.len()).contains(&checked()))
            .on_change(move |next| items.iter().for_each(|item| item.set(next))),
        column((
            item("Morning", items[0]),
            item("Noon", items[1]),
            item("Evening", items[2]),
        ))
        .padding_xy(SPACE.l, 0.0),
    ))
}
