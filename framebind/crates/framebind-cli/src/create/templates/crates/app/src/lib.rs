#![forbid(unsafe_code)]
//! The app's views: one screen with a counter.

use framebind_core::{Align, Justify, LiveRegion, View, signal};
use framebind_widgets::{ColorRole, SPACE, TypeRole, button, column, text};

/// The title on the screen.
pub const NAME: &str = "{{label}}";

/// The app's root view.
pub fn app() -> impl View {
    // Only the text that reads the signal is updated when the count changes.
    let count = signal(0_u32);
    column((
        text(NAME).style(TypeRole::Display),
        // A screen reader reads the name with the number, and announces each new count.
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
