//! S11, a glass sheet: S3's page of cards under a full-width sheet of the thickest glass, half way
//! up and settled.

use framebind_core::{
    BuildCx, Dimension, Direction, ElementId, LayoutStyle, Offsets, Position, Transform, View,
    signal,
};
use framebind_widgets::{SPACE, TypeRole, button, column, text};

use super::super::{Controls, feed};
use super::material::{Material, Tier};
use super::{Pane, padded, whole_window};

/// The sheet's height, and how far it rises, in dp.
const SHEET_DP: f32 = 480.0;
/// The radius of its top corners, in dp.
const SHEET_RADIUS_DP: f32 = 28.0;

/// The cards, and the sheet over them, risen by the share `c.rise` of its height.
pub(crate) fn page(c: Controls) -> impl View {
    whole_window((feed::page(c.offset, false), rising(c)))
}

/// The sheet's place at the window's bottom, its content moved down by what it has not risen.
fn rising(c: Controls) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let sheet = surface(c.solid_glass).build(cx);
        let place = cx.element();
        cx.set_children(place, &[sheet]);
        cx.bind_layout(place, || LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                bottom: Some(0.0),
                start: Some(0.0),
                end: Some(0.0),
                ..Offsets::default()
            },
            height: Dimension::Dp(SHEET_DP),
            ..LayoutStyle::default()
        });
        let rise = c.rise;
        cx.bind_transform(place, move || {
            Transform::translate(0.0, SHEET_DP * (1.0 - rise.get()))
        });
        place
    }
}

fn surface(solid: bool) -> impl View {
    let layout = LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        ..LayoutStyle::default()
    };
    let top = SHEET_RADIUS_DP;
    Pane {
        layout: padded(layout, SPACE.xl),
        behind_status_bar: false,
        radii: [top, top, 0.0, 0.0],
        tier: Tier::Sheet,
        material: signal(Material::Regular),
        solid,
    }
    .holding(
        column((
            text("Glass sheet").style(TypeRole::Headline),
            text("A sheet of glass over the cards of the page.").style(TypeRole::Body),
            button("Done"),
        ))
        .gap(SPACE.m),
    )
}
