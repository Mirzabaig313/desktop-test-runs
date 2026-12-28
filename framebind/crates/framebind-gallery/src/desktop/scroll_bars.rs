//! Three scrolling columns: the bar the look chooses, a bar that always shows, and none.
//!
//! In the first column, `Density::Compact` shows the look's own bar and `Density::Touch` shows
//! none.

use framebind_core::View;
use framebind_widgets::{SPACE, ScrollBar, caption, card, column, row, scroll_view, text};

use super::Card;

pub(super) const CARD: Card = Card {
    title: "Scroll bars",
    hint: "drag a thumb, click a track, scroll",
    body,
};

const LINES: usize = 60;
const VIEW_DP: f32 = 240.0;

fn body() -> Box<dyn View> {
    Box::new(card((row((
        lines("Look", ScrollBar::Look),
        lines("Always", ScrollBar::Always),
        lines("Never", ScrollBar::Never),
    ))
    .gap(SPACE.m),)))
}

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
