//! The Lists page: a standard bar and one grouped list of screens that show the lists in
//! `framebind-widgets` (mixed row heights, pull to refresh, a lazy grid, sticky section headers)
//! beside a fixed grid. Each screen is a row of the list and its own file here; the page has one
//! tree for both layouts. `data` holds the fixtures the screens share with the Compose twin.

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

/// The label of the page's one group.
const SCREENS_LABEL: &str = "Screens";

/// The label of the fixed grid's section.
const FIXED_GRID_LABEL: &str = "Fixed grid";

/// The page, at the top of a screen of its own.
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

/// The rows of the page's group, in the order they show. A screen adds its row here.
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
