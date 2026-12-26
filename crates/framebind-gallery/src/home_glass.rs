//! The home screen, the Glass tree: the large title in the content, so it scrolls away with it,
//! the mock-up's subtitle, and three inset groups: Counter, Appearance and Pages.
//!
//! It is a view only. What it shows and what its controls do are the `Gallery` methods in
//! `home.rs` and `Page`'s table in `lib.rs`, which the Soft tree reads too, so a value set in one
//! tree shows in the other. Its controls and page rows are `home.rs`'s too ([`theme_control`],
//! [`reduce_motion_row`], [`counter_buttons`], [`page_row`]), which both trees build. Left out:
//! the hero photo and the Recent tiles (they need images) and the Appearance sheet (the
//! Appearance group stands in for it). The glass circles are the two floating buttons on the
//! Appearance group's sample.

use framebind_core::{Align, LiveRegion, View};
use framebind_widgets::{
    ColorRole, SPACE, TypeRole, column, list_section, row, snackbar_host, text, top_bar,
};

use crate::home::{counter_buttons, page_row, reduce_motion_row, room_below, theme_control};
use crate::home_glass_control::glass_controls;
use crate::layout::scrolling_title_page;
use crate::{Gallery, Page};

/// The line under the title, the mock-up's words.
const SUBTITLE: &str = "Every widget, drawn by Framebind";

/// The Glass home screen, in a snackbar host for the sample's glass snackbar, which rests above
/// the floating tab bar.
pub(crate) fn screen(g: Gallery) -> impl View {
    #[cfg(test)]
    crate::build_counts::bump(crate::build_counts::Tree::HomeGlass);
    snackbar_host(scrolling_title_page(
        top_bar("Gallery").large(),
        (
            // Lines up with the title, which sits 4 dp further in than the groups.
            column((text(SUBTITLE)
                .style(TypeRole::Body)
                .color(ColorRole::OnSurfaceMuted),))
            .padding_xy(SPACE.xs, 0.0),
            counter_section(g),
            appearance_section(g),
            pages_section(g),
            room_below(),
        ),
        Some(g.home_offset),
    ))
}

/// The Counter group: the count in Number type, then "Add one" and "Reset".
fn counter_section(g: Gallery) -> impl View {
    list_section(
        "Counter",
        (
            row((
                column((text("Count").style(TypeRole::Body),)).grow(1.0),
                text(move || g.counter().to_string())
                    .style(TypeRole::Number)
                    .live(LiveRegion::Polite),
            ))
            .align(Align::Center)
            .padding_xy(SPACE.l, SPACE.s),
            counter_buttons(g).padding_xy(SPACE.l, SPACE.m),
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
            column((theme_control(g),)).padding_xy(SPACE.l, SPACE.m),
            reduce_motion_row(g),
            column((glass_controls(g),)).padding_xy(SPACE.l, SPACE.m),
        ),
    )
}

/// The Pages group: a row for each page in the order of [`Page::ALL`], with its coloured tile,
/// its title, its count where it has one, and a chevron. The Glass Pages page shows it too.
pub(crate) fn pages_section(g: Gallery) -> impl View {
    let rows: Vec<_> = Page::ALL
        .into_iter()
        .map(|page| page_row(g, page))
        .collect();
    list_section("Pages", rows)
}
