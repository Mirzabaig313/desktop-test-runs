//! The tab bar's card: a bar of four tabs the reader can choose from, and a button that hides it
//! and shows it again, as the gallery's shell does while the soft keyboard is up.

use framebind_core::{View, signal};
use framebind_widgets::{SPACE, button, caption, card, icons, tab_bar, text};

use crate::card_header;

#[cfg(test)]
mod tests;

/// The card. The bar draws under the system's bottom inset (`Env::safe_area`), so on a phone
/// with a gesture bar it is taller here than its 80 dp.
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
