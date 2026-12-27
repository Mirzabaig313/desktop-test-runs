//! The home screen. Its root shows the Soft tree here or the Glass tree (`home_glass.rs`), by
//! the gallery's layout. The Soft tree: a large title, a Counter card, a Theme card with the
//! Reduce motion row, and the Pages as a grouped list, each page one row that opens it.
//!
//! The page's state and what its controls do are the `Gallery` methods below and `Page`'s table
//! in `lib.rs`; each tree only reads them and calls them, so neither writes any of it again.

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, LayoutStyle, LiveRegion, Semantics, View,
};
use framebind_widgets::{
    ButtonVariant, Flex, ListRow, SPACE, Segmented, SwitchRow, TypeRole, button, caption, card,
    column, list_row, list_section, row, segment, segmented, switch_row, text, top_bar,
};

use crate::home_glass;
use crate::layout::{by_layout, fixed_bar_page};
use crate::plugins::PLUGIN_COUNT;
use crate::{Gallery, Page, ThemeMode, edge_card};

/// The theme choices in the order the segmented control shows them.
pub(crate) const THEME_MODES: [(ThemeMode, &str); 3] = [
    (ThemeMode::System, "System"),
    (ThemeMode::Light, "Light"),
    (ThemeMode::Dark, "Dark"),
];

/// What the Counter card's "Add one" and "Reset", the Theme control and the Reduce motion
/// switch do, and what they read. Every tree of the home screen calls these.
impl Gallery {
    /// The counter's value, read where a binding or a build tracks it.
    pub(crate) fn counter(self) -> u32 {
        self.count.get()
    }

    /// Adds one to the counter; it stops at `u32::MAX`.
    pub(crate) fn add_one(self) {
        self.count.set(self.count.get_untracked().saturating_add(1));
    }

    /// Sets the counter back to 0.
    pub(crate) fn reset_counter(self) {
        self.count.set(0);
    }

    /// The theme the app is told to show, tracked.
    pub(crate) fn theme_mode(self) -> ThemeMode {
        ThemeMode::from_override(self.env.dark_override.get())
    }

    /// The place of the chosen theme in [`THEME_MODES`], tracked.
    pub(crate) fn theme_choice(self) -> usize {
        let now = self.theme_mode();
        THEME_MODES.iter().position(|(m, _)| *m == now).unwrap_or(0)
    }

    /// Chooses the `index`th of [`THEME_MODES`] and keeps it for the next start; an index past the
    /// end changes nothing.
    pub(crate) fn choose_theme(self, index: usize) {
        if let Some((mode, _)) = THEME_MODES.get(index) {
            self.env.dark_override.set(mode.dark_override());
            self.kept_theme.keep(*mode);
        }
    }

    /// Whether motion is reduced in the app, from the system's setting or the app's own: the
    /// value the whole app follows ([`Env::reduce_motion`](framebind_core::Env)), tracked.
    pub(crate) fn motion_reduced(self) -> bool {
        self.env.reduce_motion.get()
    }

    /// Makes the app's own choice of reduced motion `on`, which stands until the app is
    /// restarted, whatever the system's setting is.
    pub(crate) fn reduce_motion(self, on: bool) {
        self.env.reduce_motion_override.set(Some(on));
    }
}

/// The line under the title: how many pages and plugins there are, from the page table and the
/// plugin list.
pub(crate) fn subtitle_line() -> String {
    format!("{} pages and {PLUGIN_COUNT} plugins", Page::ALL.len())
}

/// The home screen, in the layout the gallery shows.
pub(crate) fn screen(g: Gallery) -> impl View {
    by_layout(g, soft_tree, home_glass::screen)
}

fn soft_tree(g: Gallery) -> impl View {
    fixed_bar_page(
        top_bar("Gallery").large(),
        (
            // Lines up with the title, which sits 4 dp further in than the cards.
            column((caption(subtitle_line()),)).padding_xy(SPACE.xs, SPACE.xs),
            counter_card(g),
            theme_card(g),
            pages_section(g),
            room_below(),
        ),
        Some(g.home_offset),
    )
}

/// The Counter card: the count in Number type beside the title, and the two buttons under them.
fn counter_card(g: Gallery) -> impl View {
    card((
        row((
            column((
                text("Counter").style(TypeRole::Headline),
                caption("A signal, no rebuild"),
            ))
            .grow(1.0),
            text(move || g.counter().to_string())
                .style(TypeRole::Number)
                .live(LiveRegion::Polite),
        ))
        .align(Align::Start)
        .gap(SPACE.m),
        counter_buttons(g),
    ))
    .gap(SPACE.l)
}

/// The Theme card: the control and, under a line across the card, the Reduce motion row.
fn theme_card(g: Gallery) -> impl View {
    edge_card(
        column((text("Theme").style(TypeRole::Label), theme_control(g))).gap(SPACE.m),
        (reduce_motion_row(g),),
    )
}

/// The Pages section: one row for each page, in the order of [`Page::ALL`].
pub(crate) fn pages_section(g: Gallery) -> impl View {
    let rows: Vec<_> = Page::ALL
        .into_iter()
        .map(|page| page_row(g, page).subtitle(page.subtitle()))
        .collect();
    list_section("Pages", rows).count(Page::ALL.len().to_string())
}

/// The row that opens `page`, as both trees show it: its coloured tile, its title, its count as
/// its value where it has one, and a chevron. The Soft tree adds the page's subtitle.
pub(crate) fn page_row(g: Gallery, page: Page) -> ListRow {
    let mut row = list_row(page.title())
        .icon_tile(page.icon(), page.tile())
        .chevron()
        .on_tap(move || page.open(g));
    if let Some(count) = page.count() {
        row = row.value(count);
    }
    row
}

/// The counter's "Add one" and "Reset", side by side.
pub(crate) fn counter_buttons(g: Gallery) -> Flex {
    row((
        button("Add one").on_tap(move || g.add_one()),
        button("Reset")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || g.reset_counter()),
    ))
    .gap(SPACE.s)
}

/// The theme choice: a segment for each of [`THEME_MODES`], the chosen one selected.
pub(crate) fn theme_control(g: Gallery) -> Segmented {
    segmented(THEME_MODES.map(|(_, name)| segment(name)))
        .selected(move || g.theme_choice())
        .on_change(move |i| g.choose_theme(i))
        .label("Theme choice")
}

/// The Reduce motion row, which makes the app's own choice of reduced motion.
pub(crate) fn reduce_motion_row(g: Gallery) -> SwitchRow {
    switch_row("Reduce motion")
        .subtitle("Shorter, simpler transitions")
        .toggled(move || g.motion_reduced())
        .on_change(move |on| g.reduce_motion(on))
}

/// The room under the last row, so the page ends a page margin above the screen's edge.
pub(crate) fn room_below() -> impl View {
    space(SPACE.l)
}

/// Empty space `dp` tall, which a screen reader skips.
pub(crate) fn space(dp: f32) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(dp),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        cx.bind_semantics(e, || Semantics {
            hidden: true,
            ..Semantics::default()
        });
        e
    }
}
