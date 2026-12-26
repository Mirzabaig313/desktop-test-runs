#![forbid(unsafe_code)]
//! The app's views: one screen with a counter. A signal holds the count; the button writes it,
//! and only the text that reads it changes, with no rebuild.

use framebind_core::{Align, Justify, LiveRegion, View, signal};
use framebind_widgets::{ColorRole, SPACE, TypeRole, button, column, text};

/// The app's name, the screen's title.
pub const NAME: &str = "{{label}}";

/// The root view: the app's name as a large title, the count, and a button that adds one to it,
/// centred inside the safe area on the theme's background.
pub fn app() -> impl View {
    let count = signal(0_u32);
    column((
        text(NAME).style(TypeRole::Display),
        // Named, so a screen reader reads "Count" with the number, and live, so it announces
        // each new count.
        text(move || count.get().to_string())
            .style(TypeRole::Number)
            .name("Count")
            .live(LiveRegion::Polite),
        button("Add one").on_tap(move || count.update(|n| *n = n.saturating_add(1))),
    ))
    .align(Align::Center)
    .justify(Justify::Center)
    .gap(SPACE.l)
    .safe_area()
    .background(ColorRole::Background)
}

#[cfg(test)]
mod tests;
