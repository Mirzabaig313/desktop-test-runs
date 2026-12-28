//! The Desktop page: a card for each group of widgets to use with a mouse and a keyboard.

use framebind_core::View;
use framebind_widgets::scaffold;

use crate::section::section;
use crate::{Gallery, top_bar};

pub(crate) mod existing;
mod expanders;
mod scroll_bars;

#[derive(Clone, Copy)]
pub(crate) struct Card {
    pub(crate) title: &'static str,
    /// What to try on the card.
    pub(crate) hint: &'static str,
    pub(crate) body: fn() -> Box<dyn View>,
}

/// The page's cards, top to bottom.
pub(crate) const CARDS: &[Card] = &[existing::CARD, expanders::CARD, scroll_bars::CARD];

pub(crate) fn screen(g: Gallery) -> impl View {
    #[cfg(test)]
    crate::build_counts::bump(crate::build_counts::Tree::Desktop);
    let cards: Vec<Box<dyn View>> = CARDS
        .iter()
        .map(|card| -> Box<dyn View> {
            Box::new(section(card.title, Some(card.hint), (card.body)()))
        })
        .collect();
    scaffold(cards).top_bar(top_bar(g, "Desktop")).scroll()
}
