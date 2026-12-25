//! The Desktop page ("Menus, tooltips, shortcuts"): one card for each group of desktop widgets,
//! in the order of [`CARDS`]. Its first card holds widgets the gallery already has (a list with
//! rows, chips, a slider and a field), for trying them with a mouse, a trackpad and the keys
//! (`existing`); its second two expanders under a line that says which are open (`expanders`).
//!
//! Each card is a section: its title in caption type above the card, and to accessibility
//! services a group named by the title. The page has one tree for both looks and both layouts:
//! its widgets take the look themselves, so a look or a layout switch repaints it and builds
//! nothing.

use framebind_core::View;
use framebind_widgets::scaffold;

use crate::section::section;
use crate::{Gallery, top_bar};

pub(crate) mod existing;
mod expanders;
mod scroll_bars;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    /// How many times this thread built the Desktop page.
    static BUILDS: Cell<u32> = const { Cell::new(0) };
}

/// How many times this thread built the Desktop page.
#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(Cell::get)
}

/// One card of the page.
#[derive(Clone, Copy)]
pub(crate) struct Card {
    /// The title above the card, which names its group to accessibility services.
    pub(crate) title: &'static str,
    /// The short line at the end of the title's line: what to try on the card.
    pub(crate) hint: &'static str,
    /// Builds the card's body, in the page's scope.
    pub(crate) body: fn() -> Box<dyn View>,
}

/// The page's cards, top to bottom. A card is one entry here and a module of its own.
pub(crate) const CARDS: &[Card] = &[
    // The widgets the gallery already has.
    existing::CARD,
    // Two expanders under the line that reads them.
    expanders::CARD,
    // Three scrolling columns: the look's bar, a bar that stays, and none.
    scroll_bars::CARD,
];

/// Runs in the screen's own scope.
pub(crate) fn screen(g: Gallery) -> impl View {
    #[cfg(test)]
    BUILDS.with(|builds| builds.set(builds.get() + 1));
    let cards: Vec<Box<dyn View>> = CARDS
        .iter()
        .map(|card| -> Box<dyn View> {
            Box::new(section(card.title, Some(card.hint), (card.body)()))
        })
        .collect();
    scaffold(cards).top_bar(top_bar(g, "Desktop")).scroll()
}
