//! The switch and the switch row in the states the design's sheet draws: off and on, disabled off
//! and on, and a row with a subtitle and one without. A press and the keyboard focus show while
//! you press a switch or Tab to it.

use framebind_core::{Align, View, signal};
use framebind_widgets::{SPACE, caption, column, row, spacer, switch, switch_row};

use crate::{card_header, edge_card};

#[cfg(test)]
mod tests;

/// The card: four switches, each with its own state, and two rows.
pub(super) fn switch_card() -> impl View {
    let reduce = signal(false);
    let wifi = signal(true);
    edge_card(
        column((
            card_header("Switch", "tap it, or Tab and Space"),
            state("Off", false, true),
            state("On", true, true),
            state("Disabled off", false, false),
            state("Disabled on", true, false),
        ))
        .gap(SPACE.s),
        (
            switch_row("Reduce motion")
                .subtitle("Shorter, simpler transitions")
                .toggled(move || reduce.get())
                .on_change(move |on| reduce.set(on)),
            switch_row("Wi-Fi")
                .toggled(move || wifi.get())
                .on_change(move |on| wifi.set(on)),
            column((caption(
                "A press widens the knob; Tab shows the focus ring.",
            ),))
            .padding(SPACE.l),
        ),
    )
}

/// One switch that starts `on`, with `label` beside it; the switch is named "`label` switch" for
/// accessibility services, so the caption and the switch are not read twice. It keeps its own
/// state, and ignores taps while `enabled` is false.
fn state(label: &'static str, on: bool, enabled: bool) -> impl View {
    let state = signal(on);
    let usable = signal(enabled);
    row((
        caption(label),
        spacer(),
        switch(format!("{label} switch"))
            .toggled(move || state.get())
            .on_change(move |next| state.set(next))
            .enabled(usable),
    ))
    .align(Align::Center)
    .gap(SPACE.s)
}
