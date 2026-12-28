//! The home screen in the Glass layout: a title that scrolls with the content, over the groups
//! Counter, Appearance and Pages. The controls and rows are those of `home.rs`.

use framebind_core::{Align, LiveRegion, View};
use framebind_widgets::{
    ColorRole, SPACE, TypeRole, column, list_section, row, snackbar_host, text, top_bar,
};

use crate::home::{counter_buttons, page_row, reduce_motion_row, room_below, theme_control};
use crate::home_glass_control::glass_controls;
use crate::layout::scrolling_title_page;
use crate::{Gallery, Page};

const SUBTITLE: &str = "Every widget, drawn by Framebind";

/// In a snackbar host, for the sample's glass snackbar.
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

/// A row for each page. The Glass Pages page shows it too.
pub(crate) fn pages_section(g: Gallery) -> impl View {
    let rows: Vec<_> = Page::ALL
        .into_iter()
        .map(|page| page_row(g, page))
        .collect();
    list_section("Pages", rows)
}
