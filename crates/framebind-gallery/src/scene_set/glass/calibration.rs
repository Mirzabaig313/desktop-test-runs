//! The glass surface of each of the two glass calibration scenes, in the middle of the window.

use framebind_core::{
    Align, BuildCx, Dimension, ElementId, Justify, LayoutStyle, Offsets, Position, View, signal,
};

use super::Pane;
use super::material::{Material, Tier};

/// 200 by 120 dp with corners of 24.
pub(crate) fn rectangle() -> impl View {
    centred([200.0, 120.0], 24.0)
}

/// 200 by 44 dp with round ends.
pub(crate) fn small_capsule() -> impl View {
    centred([200.0, 44.0], 22.0)
}

/// An empty surface of the regular glass, `width` by `height` dp, in the middle of its parent.
fn centred([width, height]: [f32; 2], radius: f32) -> impl View {
    let pane = Pane {
        layout: LayoutStyle {
            width: Dimension::Dp(width),
            height: Dimension::Dp(height),
            ..LayoutStyle::default()
        },
        behind_status_bar: false,
        radii: [radius; 4],
        tier: Tier::Bar,
        material: signal(Material::Regular),
        solid: false,
    };
    move |cx: &mut BuildCx| -> ElementId {
        let pane = pane.holding(|cx: &mut BuildCx| cx.element()).build(cx);
        let place = cx.element();
        cx.set_children(place, &[pane]);
        cx.bind_layout(place, || LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                top: Some(0.0),
                end: Some(0.0),
                bottom: Some(0.0),
                start: Some(0.0),
            },
            align_items: Align::Center,
            justify: Justify::Center,
            ..LayoutStyle::default()
        });
        place
    }
}
