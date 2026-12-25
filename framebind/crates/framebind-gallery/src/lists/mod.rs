//! The Lists page: a standard bar and one grouped list of screens that show the lists in
//! `framebind-widgets` (mixed row heights, pull to refresh, a lazy grid, sticky section headers)
//! beside a fixed grid. Each screen is a row of the list and its own file here; the page has one
//! tree for both layouts. `data` holds the fixtures the screens share with the Compose twin.

use framebind_core::View;
use framebind_widgets::{
    ColorRole, ListRow, SPACE, column, icons, list_row, list_section, scroll_view,
};

use crate::home::room_below;
use crate::{Gallery, top_bar};

pub(crate) mod data;
mod mixed;

/// The label of the page's one group.
const SCREENS_LABEL: &str = "Screens";

/// The page, at the top of a screen of its own.
pub(crate) fn screen(g: Gallery) -> impl View {
    column((
        top_bar(g, "Lists"),
        scroll_view((column((screens_section(g), room_below()))
            .gap(SPACE.m)
            .padding_xy(SPACE.l, 0.0),))
        .under_bars(),
    ))
    .grow(1.0)
}

fn screens_section(g: Gallery) -> impl View {
    list_section(SCREENS_LABEL, screen_rows(g))
}

/// The rows of the page's group, in the order they show. A screen adds its row here.
fn screen_rows(g: Gallery) -> Vec<ListRow> {
    vec![
        list_row(mixed::LABEL)
            .subtitle(mixed::SUBTITLE)
            .icon(icons::LIST, ColorRole::TileBlue)
            .chevron()
            .on_tap(move || g.nav.push(move || mixed::screen(g))),
    ]
}
