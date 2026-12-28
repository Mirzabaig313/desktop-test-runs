//! S13: glass drawn as its solid fallback. A fifth glass layer is more than the renderer plans, and
//! nothing may show through a bar over a password field.

use framebind_core::{
    BuildCx, Dimension, EditBuffer, ElementId, LayoutStyle, Offsets, Position, View, signal,
};
use framebind_widgets::secret_field;

use super::super::form::SECRET;
use super::super::{Controls, feed};
use super::material::Material;
use super::{bars, capsule, fill_parent, label, whole_window};

/// Each bar reads the label of the one before it, which makes it a glass layer of its own.
const STACK: [&str; 5] = ["First", "Second", "Third", "Fourth", "Fifth"];
/// The stacked bars' height, the place of the first, and the distance between two, in dp.
const STACK_BAR_DP: f32 = 44.0;
const STACK_TOP_DP: f32 = 180.0;
const STACK_STEP_DP: f32 = 56.0;
const STACK_SIDE_DP: f32 = 60.0;

/// The feed under the five bars, or, with `c.secret`, a password field under S10's surfaces.
pub(crate) fn page(c: Controls) -> impl View {
    let over = move |cx: &mut BuildCx| -> ElementId {
        let e = cx.element();
        cx.bind_layout(e, fill_parent);
        cx.set_pass_through(e, true);
        cx.bind_children(e, move |cx| {
            if c.secret.get() {
                over_a_secret(cx, c.solid_glass)
            } else {
                stacked_bars(cx, c.solid_glass)
            }
        });
        e
    };
    whole_window((feed::page(c.offset, false), over))
}

fn stacked_bars(cx: &mut BuildCx, solid: bool) -> Vec<ElementId> {
    let bar = |(i, name): (usize, &&'static str)| {
        let (layout, radii) = capsule(
            STACK_BAR_DP,
            Offsets {
                top: Some(STACK_TOP_DP + STACK_STEP_DP * i as f32),
                start: Some(STACK_SIDE_DP),
                end: Some(STACK_SIDE_DP),
                ..Offsets::default()
            },
        );
        bars::regular(layout, radii, solid)
            .holding(label(name))
            .build(cx)
    };
    STACK.iter().enumerate().map(bar).collect()
}

/// The field comes first, so the top bar lies over it.
fn over_a_secret(cx: &mut BuildCx, solid: bool) -> Vec<ElementId> {
    let safe_area = cx.env().safe_area;
    let mut hidden = EditBuffer::new_secret();
    hidden.set_text(SECRET);
    let field = secret_field(signal(hidden)).build(cx);
    let place = cx.element();
    cx.set_children(place, &[field]);
    cx.bind_layout(place, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(safe_area.get().top),
            start: Some(STACK_SIDE_DP),
            end: Some(STACK_SIDE_DP),
            ..Offsets::default()
        },
        height: Dimension::Dp(bars::TOP_BAR_DP),
        ..LayoutStyle::default()
    });
    vec![
        place,
        bars::top_bar(solid, signal(Material::Regular)).build(cx),
        bars::button(solid, signal(Material::Regular)).build(cx),
        bars::tab_bar(solid, signal(Material::Regular)).build(cx),
    ]
}
