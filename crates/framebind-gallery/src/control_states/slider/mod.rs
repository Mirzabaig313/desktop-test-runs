//! The slider: continuous with its value below, stepped from 0 to 10, and disabled.

use framebind_core::{Signal, View, signal};
use framebind_widgets::{SPACE, caption, card, column, divider, slider};

use crate::card_header;

#[cfg(test)]
mod tests;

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

fn kept(label: &'static str, value: Signal<f32>, enabled: bool) -> framebind_widgets::Slider {
    slider(label)
        .value(move || value.get())
        .on_change(move |v| value.set(v))
        .enabled(signal(enabled))
}
