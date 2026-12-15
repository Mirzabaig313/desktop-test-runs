//! The top bar's card: the standard form and the large title, each in the states the bar has.

use framebind_core::View;
use framebind_widgets::{SPACE, caption, card, icons, top_bar};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The card: the standard bar, the large title, and the large title with a subtitle and two icon
/// buttons. A bar's Back button needs a navigator, which a card does not have, so it shows on
/// the pushed pages instead.
pub(super) fn top_bar_card() -> impl View {
    card((
        card_header("Top bar", "standard and large"),
        caption("Standard"),
        top_bar("Details"),
        caption("Large title"),
        top_bar("Gallery").large(),
        caption("Large title, a subtitle and two buttons"),
        top_bar("Gallery")
            .large()
            .subtitle("9 pages and 2 plugins")
            .icon_button(icons::SEARCH, "Search", || {})
            .icon_button(icons::ELLIPSIS, "More", || {}),
    ))
    .gap(SPACE.s)
}
