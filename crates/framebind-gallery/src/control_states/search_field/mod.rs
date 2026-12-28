//! The search field: empty, with text and its clear button, and disabled.

use framebind_core::{EditBuffer, View, signal};
use framebind_widgets::{SPACE, caption, card, search_field};

use crate::card_header;

#[cfg(test)]
mod tests;

pub(super) fn search_field_card() -> impl View {
    let empty = signal(EditBuffer::new(""));
    let filled = signal(EditBuffer::new("Row 4"));
    let disabled = signal(EditBuffer::new(""));
    let off = signal(false);
    card((
        card_header("Search field", "empty, with text, disabled"),
        caption("Empty"),
        search_field(empty)
            .label("Search rows")
            .placeholder("Search 10,000 rows"),
        caption("With text, the clear button shows"),
        search_field(filled).label("Search again"),
        caption("Disabled"),
        search_field(disabled)
            .label("Search off")
            .placeholder("Search is off")
            .enabled(off),
    ))
    .gap(SPACE.s)
}
