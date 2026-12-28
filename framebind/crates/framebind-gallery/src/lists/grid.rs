//! The Grid screen: 10,000 square tiles in a [`virtual_grid`] of three columns.

use framebind_core::{Align, Justify, View};
use framebind_widgets::{ColorRole, Flex, GridColumns, column, text, virtual_grid};

use super::data::{TILES, tile_label, tile_role};
use super::number_of;
use crate::{Gallery, top_bar};

pub(super) const LABEL: &str = "Grid";
pub(super) const SUBTITLE: &str = "10,000 square tiles in 3 columns";

/// The columns of this screen and of the Lists page's fixed grid.
pub(super) const COLUMNS: u16 = 3;
pub(super) const GAP_DP: f32 = 2.0;

pub(super) fn screen(g: Gallery) -> impl View {
    let tiles = virtual_grid(
        || TILES as usize,
        GridColumns::Fixed(COLUMNS),
        0.0,
        |index| tile(number_of(index)).grow(1.0),
    )
    .square()
    .gap(GAP_DP)
    .under_bars();
    column((top_bar(g, LABEL), tiles)).grow(1.0)
}

pub(super) fn tile(n: u32) -> Flex {
    column((text(move || tile_label(n)).color(ColorRole::OnTile),))
        .align(Align::Center)
        .justify(Justify::Center)
        .background(tile_role(n))
}
