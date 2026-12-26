//! The tokens of the new controls on one card: the two new type roles, the five tile colours with
//! their symbol colour, and the colours of a selected, a pressed, a chosen and a switched part.

use framebind_core::{Align, IconData, View};
use framebind_widgets::{
    ColorRole, RADIUS, SPACE, TypeRole, caption, card, icon, icons, row, text,
};

use crate::card_header;

/// The padding around a tile's 18 dp icon.
const TILE_PADDING: f32 = 6.0;

/// The card: Display and Number text, the tiles, and the labelled colours.
pub(super) fn tokens_card() -> impl View {
    card((
        card_header("New tokens", "type and colour roles"),
        text("Display, a page's title").style(TypeRole::Display),
        row((
            text("1,284").style(TypeRole::Number),
            caption("Number, a large figure"),
        ))
        .align(Align::Center)
        .gap(SPACE.s),
        row((
            tile(ColorRole::TileBlue, icons::HOUSE, "Blue tile"),
            tile(ColorRole::TileOrange, icons::LAYOUT_GRID, "Orange tile"),
            tile(
                ColorRole::TilePurple,
                icons::TEXT_CURSOR_INPUT,
                "Purple tile",
            ),
            tile(ColorRole::TileIndigo, icons::FLASK_CONICAL, "Indigo tile"),
            tile(ColorRole::TileGreen, icons::LIST, "Green tile"),
        ))
        .gap(SPACE.s),
        row((
            swatch("Selected", ColorRole::AccentTint, ColorRole::OnSurface),
            swatch(
                "Strong tint",
                ColorRole::AccentTintStrong,
                ColorRole::OnSurface,
            ),
            swatch("Pressed", ColorRole::FillPressed, ColorRole::OnSurface),
            swatch("Chip on", ColorRole::ChipOn, ColorRole::OnChipOn),
            swatch("Switch on", ColorRole::SwitchOn, ColorRole::SwitchKnob),
            swatch("Switch off", ColorRole::SwitchOff, ColorRole::SwitchKnob),
        ))
        .wrap()
        .gap(SPACE.s),
        row((
            icon(icons::SETTINGS).size(18.0).color(ColorRole::Icon),
            text("Icon, then faint text").color(ColorRole::OnSurfaceFaint),
        ))
        .align(Align::Center)
        .gap(SPACE.s),
    ))
    .gap(SPACE.s)
}

/// An icon tile: `icon` in the symbol colour on the tile's fill. The tile is named by `label`.
fn tile(fill: ColorRole, glyph: IconData, label: &'static str) -> impl View {
    row((icon(glyph).size(18.0).color(ColorRole::OnTile).label(label),))
        .padding(TILE_PADDING)
        .background(fill)
        .radius(RADIUS.s)
}

/// A capsule of `fill` with `label` in `on`.
fn swatch(label: &'static str, fill: ColorRole, on: ColorRole) -> impl View {
    row((text(label).style(TypeRole::Caption).color(on),))
        .padding_xy(SPACE.m, SPACE.xs)
        .background(fill)
        .radius(RADIUS.full)
}
