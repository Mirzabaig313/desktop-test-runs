//! The home screen: a counter, the theme choice with Reduce motion, and the list of pages.
//!
//! The `Gallery` methods here hold what the controls do. The Soft tree here and the Glass tree in
//! `home_glass.rs` both call them.

use framebind_core::{Align, BuildCx, Dimension, ElementId, LayoutStyle, LiveRegion, View};
use framebind_widgets::{
    ButtonVariant, Flex, ListRow, SPACE, Segmented, SwitchRow, TypeRole, button, caption, card,
    column, list_row, list_section, row, segment, segmented, switch_row, text, top_bar,
};

use crate::home_glass;
use crate::layout::{by_layout, fixed_bar_page};
use crate::plugins::PLUGIN_COUNT;
use crate::{Gallery, Page, ThemeMode, edge_card, hide_from_readers};

pub(crate) const THEME_MODES: [(ThemeMode, &str); 3] = [
    (ThemeMode::System, "System"),
    (ThemeMode::Light, "Light"),
    (ThemeMode::Dark, "Dark"),
];

impl Gallery {
    pub(crate) fn counter(self) -> u32 {
        self.count.get()
    }

    pub(crate) fn add_one(self) {
        self.count.set(self.count.get_untracked().saturating_add(1));
    }

    pub(crate) fn reset_counter(self) {
        self.count.set(0);
    }

    /// The chosen theme.
    pub(crate) fn theme_mode(self) -> ThemeMode {
        ThemeMode::from_override(self.env.dark_override.get())
    }

    /// The place of the chosen theme in [`THEME_MODES`].
    pub(crate) fn theme_choice(self) -> usize {
        let now = self.theme_mode();
        THEME_MODES.iter().position(|(m, _)| *m == now).unwrap_or(0)
    }

    /// Chooses the theme at `index` and keeps it for the next start.
    pub(crate) fn choose_theme(self, index: usize) {
        if let Some((mode, _)) = THEME_MODES.get(index) {
            self.env.dark_override.set(mode.dark_override());
            self.kept_theme.keep(*mode);
        }
    }

    /// Whether motion is reduced, by the system or by the app.
    pub(crate) fn motion_reduced(self) -> bool {
        self.env.reduce_motion.get()
    }

    /// The app's own choice, which overrides the system's until the app restarts.
    pub(crate) fn reduce_motion(self, on: bool) {
        self.env.reduce_motion_override.set(Some(on));
    }
}

pub(crate) fn subtitle_line() -> String {
    format!("{} pages and {PLUGIN_COUNT} plugins", Page::ALL.len())
}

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

fn theme_card(g: Gallery) -> impl View {
    edge_card(
        column((text("Theme").style(TypeRole::Label), theme_control(g))).gap(SPACE.m),
        (reduce_motion_row(g),),
    )
}

pub(crate) fn pages_section(g: Gallery) -> impl View {
    let rows: Vec<_> = Page::ALL
        .into_iter()
        .map(|page| page_row(g, page).subtitle(page.subtitle()))
        .collect();
    list_section("Pages", rows).count(Page::ALL.len().to_string())
}

/// The row that opens `page`, for both trees.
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

pub(crate) fn counter_buttons(g: Gallery) -> Flex {
    row((
        button("Add one").on_tap(move || g.add_one()),
        button("Reset")
            .variant(ButtonVariant::Tonal)
            .on_tap(move || g.reset_counter()),
    ))
    .gap(SPACE.s)
}

pub(crate) fn theme_control(g: Gallery) -> Segmented {
    segmented(THEME_MODES.map(|(_, name)| segment(name)))
        .selected(move || g.theme_choice())
        .on_change(move |i| g.choose_theme(i))
        .label("Theme choice")
}

pub(crate) fn reduce_motion_row(g: Gallery) -> SwitchRow {
    switch_row("Reduce motion")
        .subtitle("Shorter, simpler transitions")
        .toggled(move || g.motion_reduced())
        .on_change(move |on| g.reduce_motion(on))
}

pub(crate) fn room_below() -> impl View {
    space(SPACE.l)
}

/// Empty space `dp` tall, hidden from screen readers.
pub(crate) fn space(dp: f32) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, move || LayoutStyle {
            height: Dimension::Dp(dp),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        hide_from_readers(cx, e);
        e
    }
}
