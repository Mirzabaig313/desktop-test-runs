//! The Grid screen: a [`virtual_grid`] of the 10,000 tiles of [`data`](super::data) in three
//! square columns, 2 dp apart, each tile its label on a fill of the theme. The Compose twin draws
//! the same screen from the same fixtures.
//!
//! One tree for both layouts, as the page that opens it. The tile numbers run from 1, as the
//! fixtures do; cell `index` is tile `index + 1`.

use framebind_core::{Align, Justify, View};
use framebind_widgets::{ColorRole, Flex, GridColumns, column, text, virtual_grid};

use super::data::{TILES, tile_label, tile_role};
use crate::{Gallery, top_bar};

/// The Lists page's row for the screen, and the bar's title.
pub(super) const LABEL: &str = "Grid";
/// The row's line under its label.
pub(super) const SUBTITLE: &str = "10,000 square tiles in 3 columns";

/// The columns of the screen, and of the page's fixed grid.
pub(super) const COLUMNS: u16 = 3;
/// The space between the tiles, in dp.
pub(super) const GAP_DP: f32 = 2.0;

/// The screen, in its own scope.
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

/// The number of the tile in cell `index`.
fn number_of(index: usize) -> u32 {
    u32::try_from(index).map_or(u32::MAX, |i| i.saturating_add(1))
}

/// Tile `n`: its label in the middle of its fill.
pub(super) fn tile(n: u32) -> Flex {
    column((text(move || tile_label(n)).color(ColorRole::OnTile),))
        .align(Align::Center)
        .justify(Justify::Center)
        .background(tile_role(n))
}
