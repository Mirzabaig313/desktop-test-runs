//! S4, a page of text: paragraphs that fill the screen and run past it.

use framebind_core::{Signal, View};
use framebind_widgets::{SPACE, TypeRole, column, scroll_view, text};

/// Fixed fixture paragraphs, repeated down the page.
const PARAGRAPHS: [&str; 3] = [
    "The first paragraph of the fixture page holds plain sentences of ordinary length. They \
     wrap at the edge of the column and break only between words, as body text does.",
    "A second paragraph follows with different words, so the atlas holds more than one set of \
     shapes: numbers such as 1234567890, punctuation, and a few longer words like \
     configuration and measurement.",
    "The third paragraph is short.",
];

/// How many times the paragraphs repeat: past the screen at both configurations.
const REPEATS: usize = 6;

/// The page, scrolled by `offset` (dp).
pub(crate) fn page(offset: Signal<f32>) -> impl View {
    let paragraphs: Vec<_> = PARAGRAPHS
        .iter()
        .cycle()
        .take(PARAGRAPHS.len() * REPEATS)
        .map(|p| text(*p).style(TypeRole::Body))
        .collect();
    scroll_view((column(paragraphs).gap(SPACE.m).padding(SPACE.l),)).offset(offset)
}
