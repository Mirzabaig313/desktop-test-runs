//! S8: a settled dialog drawn at scale 0.95, for a scaled panel with text, an icon, a border, a
//! shadow and a button.
//!
//! The scene builds its own dialog, because the `dialog` widget never rests at a scale.

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, Justify, LayoutStyle, Offsets,
    Position, Signal, Transform, View, Visual,
};
use framebind_widgets::{RADIUS, SPACE, TypeRole, button, default_theme, icon, icons, row, text};

use super::{Controls, sheets};

/// About the panel's centre.
const PANEL_SCALE: f32 = 0.95;
const PANEL_MAX_WIDTH_DP: f32 = 560.0;
const BORDER_DP: f32 = 1.0;

pub(super) fn page(c: Controls) -> impl View {
    sheets::page_over(c, scaled_dialog(c.dialog))
}

/// An absolute box `by` dp inside its parent on every side.
fn inset(by: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(by),
            end: Some(by),
            bottom: Some(by),
            start: Some(by),
        },
        ..LayoutStyle::default()
    }
}

/// The dialog's layer, empty while the dialog is closed.
fn scaled_dialog(open: Signal<bool>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let layer = cx.element();
        cx.bind_layout(layer, || inset(0.0));
        cx.set_pass_through(layer, true);
        cx.bind_children(layer, move |cx| {
            if open.get() {
                vec![overlay(cx)]
            } else {
                Vec::new()
            }
        });
        layer
    }
}

fn overlay(cx: &mut BuildCx) -> ElementId {
    let (dark, safe_area) = (cx.env().dark, cx.env().safe_area);
    let overlay = cx.element();
    cx.bind_layout(overlay, || inset(0.0));
    cx.set_pass_through(overlay, true);
    cx.set_on_top(overlay, true);

    let scrim = cx.element();
    cx.bind_layout(scrim, || inset(0.0));
    cx.bind_visual(scrim, move || {
        Visual::default().background(default_theme(dark.get()).colors.scrim)
    });

    let center = cx.element();
    cx.bind_layout(center, move || {
        let area = safe_area.get();
        LayoutStyle {
            padding: Edges {
                top: area.top + SPACE.l,
                end: area.end + SPACE.l,
                bottom: area.bottom + SPACE.l,
                start: area.start + SPACE.l,
            },
            align_items: Align::Center,
            justify: Justify::Center,
            ..inset(0.0)
        }
    });
    cx.set_pass_through(center, true);

    let panel = panel(cx, dark);
    let scaler = cx.element();
    cx.bind_layout(scaler, || LayoutStyle {
        direction: Direction::Column,
        width: Dimension::Percent(100.0),
        max_width: Dimension::Dp(PANEL_MAX_WIDTH_DP),
        ..LayoutStyle::default()
    });
    cx.set_pass_through(scaler, true);
    cx.set_children(scaler, &[panel]);
    cx.bind_transform(scaler, || Transform::scale(PANEL_SCALE));
    cx.set_children(center, &[scaler]);
    cx.set_children(overlay, &[scrim, center]);
    overlay
}

fn panel(cx: &mut BuildCx, dark: Signal<bool>) -> ElementId {
    let heading = row((
        icon(icons::INFO),
        text("Fixture dialog").style(TypeRole::Headline),
    ))
    .gap(SPACE.s)
    .align(Align::Center)
    .build(cx);
    let body = text("A dialog over the sheet and the cards.")
        .style(TypeRole::Body)
        .build(cx);
    let actions = row((button("Close"),)).justify(Justify::End).build(cx);
    let panel = cx.element();
    cx.set_children(panel, &[heading, body, actions]);
    cx.bind_layout(panel, || LayoutStyle {
        direction: Direction::Column,
        gap: SPACE.l,
        padding: Edges::all(SPACE.xl),
        width: Dimension::Percent(100.0),
        ..LayoutStyle::default()
    });
    cx.bind_visual(panel, move || {
        let dark = dark.get();
        let t = default_theme(dark);
        Visual::default()
            .background(t.colors.surface)
            .radii([RADIUS.l; 4])
            .border((BORDER_DP, t.colors.outline))
            .shadow(t.levels.overlay.shadow)
    });
    panel
}
