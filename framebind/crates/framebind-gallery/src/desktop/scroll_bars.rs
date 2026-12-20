//! The Desktop page's Scroll bars card: three scrolling columns of 60 lines side by side, with the
//! bar the look and the density choose, a bar that stays, and none. At `Compact` the first shows
//! the look's bar (Glass: a thin one that fades after scrolling; Soft: one that stays); at `Touch`
//! only the second has one. The lines are plain text, not list rows, so the page's first card
//! keeps the only list.

use framebind_core::View;
use framebind_widgets::{SPACE, ScrollBar, caption, card, column, row, scroll_view, text};

use super::Card;

/// The card's entry in the page's list.
pub(super) const CARD: Card = Card {
    title: "Scroll bars",
    hint: "drag a thumb, click a track, scroll",
    body: body_boxed,
};

/// How many lines each column holds.
const LINES: usize = 60;
/// How tall each column's view is, in dp.
const VIEW_DP: f32 = 240.0;

fn body_boxed() -> Box<dyn View> {
    Box::new(body())
}

/// The card: the three columns in a row, each under its caption.
fn body() -> impl View {
    card((row((
        lines("Look", ScrollBar::Look),
        lines("Always", ScrollBar::Always),
        lines("Never", ScrollBar::Never),
    ))
    .gap(SPACE.m),))
}

/// One scroll view of [`LINES`] lines with `bar`, under the caption `name`.
fn lines(name: &'static str, bar: ScrollBar) -> impl View {
    let lines: Vec<_> = (1..=LINES).map(|i| text(format!("Line {i}"))).collect();
    column((
        caption(name),
        scroll_view((column(lines).gap(SPACE.xs),))
            .extent(VIEW_DP)
            .scroll_bar(bar),
    ))
    .gap(SPACE.xs)
    .grow(1.0)
}
