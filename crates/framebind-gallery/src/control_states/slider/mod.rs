//! The slider in the states it draws: continuous, with its value written under it; stepped from
//! 0 to 10 by 1; and disabled. A press, a drag, the pointer and the keyboard focus show while you
//! press the thumb, drag it, hover it or Tab to it; the arrow keys, Home, End and the page keys
//! move it.

use framebind_core::{Signal, View, signal};
use framebind_widgets::{SPACE, caption, card, column, divider, slider};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The card: the three sliders, each under a caption that says what it shows.
pub(super) fn slider_card() -> impl View {
    let volume = signal(0.4_f32);
    card((
        card_header("Slider", "drag it, or Tab and the arrows"),
        column((
            caption("Continuous"),
            slider("Volume")
                .value(move || volume.get())
                .on_change(move |v| volume.set(v)),
            caption(move || format!("Value {:.2}", volume.get())),
        )),
        divider(),
        column((
            caption("Stepped, 0 to 10 by 1"),
            kept("Rating", signal(3.0), true).range(0.0, 10.0).step(1.0),
        )),
        divider(),
        column((caption("Disabled"), kept("Brightness", signal(0.6), false))),
    ))
    .gap(SPACE.s)
}

/// A slider named `label` that keeps its value in `value`, which a move writes; it takes no input
/// while `enabled` is false.
fn kept(label: &'static str, value: Signal<f32>, enabled: bool) -> framebind_widgets::Slider {
    slider(label)
        .value(move || value.get())
        .on_change(move |v| value.set(v))
        .enabled(signal(enabled))
}
