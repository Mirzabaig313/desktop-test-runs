//! The Lists page: a row for each screen that shows a kind of list, and a fixed grid below them.

use framebind_core::View;
use framebind_widgets::{ColorRole, ListRow, icons, list_row, list_section};

use crate::home::room_below;
use crate::layout::fixed_bar_page;
use crate::section::section;
use crate::{Gallery, top_bar};

pub(crate) mod data;
mod grid;
mod mixed;
pub(crate) mod refresh;
mod sections;

const SCREENS_LABEL: &str = "Screens";

const FIXED_GRID_LABEL: &str = "Fixed grid";

pub(crate) fn screen(g: Gallery) -> impl View {
    fixed_bar_page(
        top_bar(g, "Lists"),
        (screens_section(g), fixed_grid_section(), room_below()),
        None,
    )
}

fn screens_section(g: Gallery) -> impl View {
    list_section(SCREENS_LABEL, screen_rows(g))
}

/// Six tiles in a [`grid`](fn@framebind_widgets::grid), which scrolls with the page.
fn fixed_grid_section() -> impl View {
    let tiles: Vec<_> = (1..=data::FIXED_TILES)
        .map(|n| grid::tile(n).aspect_ratio(1.0))
        .collect();
    section(
        FIXED_GRID_LABEL,
        None,
        framebind_widgets::grid(grid::COLUMNS, tiles).gap(grid::GAP_DP),
    )
}

fn screen_rows(g: Gallery) -> Vec<ListRow> {
    vec![
        list_row(mixed::LABEL)
            .subtitle(mixed::SUBTITLE)
            .icon_tile(icons::LIST, ColorRole::TileBlue)
            .chevron()
            .on_tap(move || g.nav.push(move || mixed::screen(g))),
        list_row(refresh::LABEL)
            .subtitle(refresh::SUBTITLE)
            .icon_tile(icons::REFRESH_CW, ColorRole::TileGreen)
            .chevron()
            .on_tap(move || g.nav.push(move || refresh::screen(g))),
        list_row(grid::LABEL)
            .subtitle(grid::SUBTITLE)
            .icon_tile(icons::LAYOUT_GRID, ColorRole::TileOrange)
            .chevron()
            .on_tap(move || g.nav.push(move || grid::screen(g))),
        list_row(sections::LABEL)
            .subtitle(sections::SUBTITLE)
            .icon_tile(icons::LAYERS, ColorRole::TilePurple)
            .chevron()
            .on_tap(move || g.nav.push(move || sections::screen(g))),
    ]
}

/// The number of the item at `index`. Rows, notes and tiles are numbered from 1.
fn number_of(index: usize) -> u32 {
    u32::try_from(index).map_or(u32::MAX, |i| i.saturating_add(1))
}
