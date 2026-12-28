//! Two expanders, one closed and one open at the start, under a line that says which are open.

use framebind_core::{Signal, View, signal};
use framebind_widgets::{SPACE, caption, card, column, expander, text};

use super::Card;

pub(super) const CARD: Card = Card {
    title: "Expanders",
    hint: "a click, Enter, Space, Left and Right",
    body,
};

fn body() -> Box<dyn View> {
    let details = signal(false);
    let shortcuts = signal(true);
    Box::new(
        card((
            caption(move || open_line(details, shortcuts)).max_lines(1),
            expander("Details", || {
                column((
                    text("Created on 12 December"),
                    caption("The body is built while the expander is open."),
                ))
                .gap(SPACE.xs)
            })
            .expanded(details),
            expander("Shortcuts", || {
                column((
                    text("Enter or Space opens and closes"),
                    text("Right opens"),
                    text("Left closes"),
                ))
                .gap(SPACE.xs)
            })
            .expanded(shortcuts),
        ))
        .gap(SPACE.s),
    )
}

fn open_line(details: Signal<bool>, shortcuts: Signal<bool>) -> String {
    let word = |open: bool| if open { "open" } else { "closed" };
    format!(
        "Details {}, Shortcuts {}",
        word(details.get()),
        word(shortcuts.get())
    )
}
