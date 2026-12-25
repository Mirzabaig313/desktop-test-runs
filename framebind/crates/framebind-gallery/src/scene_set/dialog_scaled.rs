//! S8, dialog at 0.95: S3's page with a dialog over it, the dialog's panel drawn at
//! `Transform::scale(0.95)` about its centre, settled: a scaled panel for the renderer to draw.
//!
//! The dialog is not the `dialog` widget, whose motion has no scale: the scene builds a dialog
//! of its own parts (a scrim, a centred panel, a box round the panel that carries the scale)
//! from the public API of `framebind-core` and `framebind-widgets`, so the scale feature keeps
//! a scene whatever the widget's motion is. The panel has what a scaled box has to draw: text,
//! an icon, a border, a shadow and a button. The border and the icon are not the widget's (it
//! has neither); the layout copies the widget's (a scrim over the window, a panel centred in
//! the safe area, at most 560 dp wide) and can drift from it when the widget changes.

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, Justify, LayoutStyle, Offsets,
    Position, Signal, Transform, View, Visual,
};
use framebind_widgets::{RADIUS, SPACE, TypeRole, button, default_theme, icon, icons, row, text};

use super::{Controls, sheets};

/// The scale of the panel, about its centre.
const PANEL_SCALE: f32 = 0.95;
/// The widest the panel gets, in dp.
const PANEL_MAX_WIDTH_DP: f32 = 560.0;
/// The panel's border, in dp.
const BORDER_DP: f32 = 1.0;

/// S3's cards and sheet, and the scaled dialog over them, open while `c.dialog` holds.
pub(super) fn page(c: Controls) -> impl View {
    sheets::page_over(c, scaled_dialog(c.dialog))
}

/// An absolute box `by` dp inside its parent's on every side (negative: outside).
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

/// The dialog's layer, which holds the scrim and the panel while `open` holds and nothing
/// otherwise.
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

/// The scrim and the centred, scaled panel, above everything else.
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

/// The panel: a surface with a border and a shadow, holding an icon and a title, a line of text
/// and a button.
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
