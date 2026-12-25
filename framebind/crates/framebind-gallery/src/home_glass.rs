//! The home screen, the Glass tree: the large title in the content, so it scrolls away with it,
//! the mock-up's subtitle, and three inset groups: Counter, Appearance and Pages.
//!
//! It is a view only. What it shows and what its controls do are the `Gallery` methods in
//! `home.rs` and `Page`'s table in `lib.rs`, which the Soft tree reads too, so a value set in one
//! tree shows in the other. Left out: the hero photo and the Recent tiles (they need images) and
//! the Appearance sheet (the Appearance group stands in for it). The glass circles are the two
//! floating buttons on the Appearance group's sample.

use framebind_core::{Align, View};
use framebind_widgets::{
    ButtonVariant, ColorRole, SPACE, TypeRole, button, column, list_row, list_section, row,
    scroll_view, segment, segmented, snackbar_host, switch_row, text, top_bar,
};

use crate::home::{THEME_MODES, room_below};
use crate::home_glass_control::glass_controls;
use crate::{Gallery, Page, count_line_styled};

/// The line under the title, the mock-up's words.
const SUBTITLE: &str = "Every widget, drawn by Framebind";

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    /// How many times this thread built the Glass home screen.
    static BUILDS: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(Cell::get)
}

/// The Glass home screen, in a snackbar host for the sample's glass snackbar, which rests above
/// the floating tab bar.
pub(crate) fn screen(g: Gallery) -> impl View {
    #[cfg(test)]
    BUILDS.with(|builds| builds.set(builds.get() + 1));
    snackbar_host(
        column((scroll_view((column((
            top_bar("Gallery").large(),
            column((
                // Lines up with the title, which sits 4 dp further in than the groups.
                column((text(SUBTITLE)
                    .style(TypeRole::Body)
                    .color(ColorRole::OnSurfaceMuted),))
                .padding_xy(SPACE.xs, 0.0),
                counter_section(g),
                appearance_section(g),
                pages_section(g),
                room_below(),
            ))
            .gap(SPACE.m)
            .padding_xy(SPACE.l, 0.0),
        )),))
        .offset(g.home_offset)
        .under_bars(),))
        .grow(1.0),
    )
}

/// The Counter group: the count in Number type, then "Add one" and "Reset".
fn counter_section(g: Gallery) -> impl View {
    list_section(
        "Counter",
        (
            row((
                column((text("Count").style(TypeRole::Body),)).grow(1.0),
                count_line_styled(TypeRole::Number, move || g.counter().to_string()),
            ))
            .align(Align::Center)
            .padding_xy(SPACE.l, SPACE.s),
            row((
                button("Add one").on_tap(move || g.add_one()),
                button("Reset")
                    .variant(ButtonVariant::Tonal)
                    .on_tap(move || g.reset_counter()),
            ))
            .gap(SPACE.s)
            .padding_xy(SPACE.l, SPACE.m),
        ),
    )
}

/// The Appearance group, which stands in for the mock-up's Appearance sheet: the theme choice
/// and the Reduce motion switch, the two settings the app holds itself, then the glass
/// controls, which set the material and the transparency of every glass surface of the app.
fn appearance_section(g: Gallery) -> impl View {
    list_section(
        "Appearance",
        (
            column((segmented(THEME_MODES.map(|(_, name)| segment(name)))
                .selected(move || g.theme_choice())
                .on_change(move |i| g.choose_theme(i))
                .label("Theme choice"),))
            .padding_xy(SPACE.l, SPACE.m),
            switch_row("Reduce motion")
                .subtitle("Shorter, simpler transitions")
                .toggled(move || g.motion_reduced())
                .on_change(move |on| g.reduce_motion(on)),
            column((glass_controls(g),)).padding_xy(SPACE.l, SPACE.m),
        ),
    )
}

/// The Pages group: a row for each page in the order of [`Page::ALL`], with its coloured tile,
/// its title, its count where it has one, and a chevron. The Glass Pages page shows it too.
pub(crate) fn pages_section(g: Gallery) -> impl View {
    let rows: Vec<_> = Page::ALL
        .into_iter()
        .map(|page| {
            let mut row = list_row(page.title())
                .icon(page.icon(), page.tile())
                .chevron()
                .on_tap(move || page.open(g));
            if let Some(count) = page.count() {
                row = row.value(count);
            }
            row
        })
        .collect();
    list_section("Pages", rows)
}
