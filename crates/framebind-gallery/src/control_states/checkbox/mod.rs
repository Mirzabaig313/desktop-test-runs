//! The checkbox in every state, and a select-all group that uses the mixed state.

use framebind_core::{Align, View, signal};
use framebind_widgets::{SPACE, caption, card, checkbox, column, divider, row};

use crate::card_header;

#[cfg(test)]
mod tests;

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

/// A checkbox that keeps its own state, starting `on` or `mixed`.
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

/// The box without a drawn label. "Box only" is its name for screen readers.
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

/// "All reminders" is checked when all three items are and partly checked when some are.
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
