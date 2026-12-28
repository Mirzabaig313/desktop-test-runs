//! The tab bar with four tabs, and a button that hides it.

use framebind_core::{View, signal};
use framebind_widgets::{SPACE, button, caption, card, icons, tab_bar, text};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The bar extends under the bottom safe area, so it is taller on a phone with a gesture bar.
pub(super) fn tab_bar_card() -> impl View {
    let selected = signal(0_usize);
    let hide = signal(false);
    card((
        card_header("Tab bar", "four tabs"),
        text(move || format!("Open tab: {}", selected.get() + 1))
            .style(framebind_widgets::TypeRole::Caption),
        tab_bar(selected)
            .tab("Home", |t| t.icon(icons::HOUSE))
            .tab("Pages", |t| t.icon(icons::LAYOUT_GRID))
            .tab("Fields", |t| t.icon(icons::TEXT_CURSOR_INPUT))
            .tab("Lab", |t| t.icon(icons::FLASK_CONICAL))
            .hidden(move || hide.get()),
        caption("Hidden while the keyboard is up"),
        button("Hide or show the bar").on_tap(move || hide.set(!hide.get_untracked())),
    ))
    .gap(SPACE.s)
}
