//! The top bar's card: the standard form and the large title, each in the states the bar has.

use framebind_core::{View, signal};
use framebind_widgets::{SPACE, TypeRole, caption, card, icons, text, top_bar};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The card: the standard bar, the standard bar with a subtitle and two icon buttons, the large
/// title, and the large title with a subtitle and two icon buttons. The four buttons count their
/// taps in one line under the header. A bar's Back button needs a navigator, which a card does
/// not have, so it shows on the pushed pages instead.
pub(super) fn top_bar_card() -> impl View {
    let taps = signal(0_u32);
    let tap = move || taps.set(taps.get_untracked().saturating_add(1));
    card((
        card_header("Top bar", "standard and large"),
        text(move || format!("Bar buttons tapped: {}", taps.get())).style(TypeRole::Caption),
        caption("Standard"),
        top_bar("Details"),
        caption("Standard, a subtitle and two buttons"),
        top_bar("Inbox")
            .subtitle("3 unread")
            .icon_button(icons::SEARCH, "Search", tap)
            .icon_button(icons::REFRESH_CW, "Refresh", tap),
        caption("Large title"),
        top_bar("Gallery").large(),
        caption("Large title, a subtitle and two buttons"),
        top_bar("Gallery")
            .large()
            .subtitle("9 pages and 2 plugins")
            .icon_button(icons::SEARCH, "Search", tap)
            .icon_button(icons::ELLIPSIS, "More", tap),
    ))
    .gap(SPACE.s)
}
