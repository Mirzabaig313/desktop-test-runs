//! The refresh indicator: a circle over the content, with an arrow while it is pulled and a spinner
//! while the refresh runs.
//!
//! It hangs in a strip beside the content, which moves forward by the offset to stay at the
//! viewport's top. A window in the strip cuts the circle off at the top inset. A pull changes one
//! transform and the arrow's paint, and never the layout.

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, ElementId, Justify, LayoutStyle, Offsets, Painter,
    Position, Rgba, Signal, Transform, View, Visual,
};

use super::{MAX_PULL_DP, Pull, REFRESH_TRIGGER_DP};
use crate::containers::{hidden, raised_sheet};
use crate::icon::square;
use crate::look::{ThemeSource, theme_source};
use crate::progress::spinner;
use crate::scroll::Inset;

/// Material 3's `SpinnerContainerSize`.
pub(super) const CIRCLE_DP: f32 = 40.0;
/// Material 3's `SpinnerSize`.
const SPINNER_DP: f32 = 16.0;
/// Material 3's `StrokeWidth`, and its `ArcRadius` (5.5) with half the line.
const STROKE_DP: f32 = 2.5;
const ARC_RADIUS_DP: f32 = 5.5 + STROKE_DP / 2.0;
/// Across and along the arc. Material 3's `ArrowWidth` and `ArrowHeight`.
const HEAD_DP: (f32, f32) = (10.0, 5.0);
/// The arc of a full pull as a share of the ring. Material 3's `MaxProgressArc`.
const MAX_ARC: f32 = 0.8;
/// The share of the pull before the arrow starts to grow, as in Material 3.
const ARROW_FROM: f32 = 0.4;
/// The side of the arrow's canvas.
const ARROW_DP: f32 = 28.0;
/// Straight pieces of the arc, each within 0.04 dp of the curve.
const ARC_PIECES: usize = 24;
/// The least length of the strip, in viewports. Nothing in it is painted unless part of it is in
/// view, however far the view is scrolled.
const STRIP_VIEWPORTS: f32 = 1.25;

impl Pull {
    /// Builds the strip for the view `viewport`, which shows `content` at the offset `shown`.
    pub(crate) fn build_indicator(
        self: &Rc<Self>,
        cx: &mut BuildCx,
        (viewport, content): (ElementId, ElementId),
        shown: Signal<f32>,
        inset: Inset,
    ) -> ElementId {
        let strip = cx.element();
        cx.set_pass_through(strip, true);
        let showing = self.showing;
        let (view, content) = (cx.frame_signal(viewport), cx.frame_signal(content));
        cx.bind_layout(strip, move || {
            let length = if showing.get() {
                content.get().h.max(view.get().h * STRIP_VIEWPORTS)
            } else {
                0.0
            };
            LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    top: Some(0.0),
                    bottom: None,
                    start: Some(0.0),
                    end: Some(0.0),
                },
                height: Dimension::Dp(length),
                ..LayoutStyle::default()
            }
        });
        // Reads the offset only while the indicator shows, so other scrolls do nothing here.
        cx.bind_transform(strip, move || {
            Transform::translate(0.0, if showing.get() { shown.get() } else { 0.0 })
        });
        let pull = Rc::clone(self);
        cx.bind_children(strip, move |cx| {
            if showing.get() {
                vec![window(cx, &pull, inset)]
            } else {
                Vec::new()
            }
        });
        strip
    }
}

/// The part of the view in which the circle shows, from the top inset down.
fn window(cx: &mut BuildCx, pull: &Rc<Pull>, inset: Inset) -> ElementId {
    let window = cx.element();
    let source = theme_source(cx);
    cx.set_pass_through(window, true);
    cx.bind_layout(window, move || LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: Some(inset.get().start()),
            start: Some(0.0),
            end: Some(0.0),
            bottom: None,
        },
        height: Dimension::Dp(MAX_PULL_DP + shadow_reach(source)),
        direction: Direction::Column,
        align_items: Align::Center,
        ..LayoutStyle::default()
    });
    cx.bind_visual(window, || Visual::default().clip(true));
    let place = pull.place;
    cx.bind_transform(window, move || {
        Transform::translate(0.0, place.get() - CIRCLE_DP)
    });
    let circle = circle(cx, pull, source);
    cx.set_children(window, &[circle]);
    window
}

/// How far below a raised surface its shadow shows, in dp. It fades out within three blurs.
fn shadow_reach(source: ThemeSource) -> f32 {
    let shadow = source.get().levels.raised.shadow;
    shadow.map_or(0.0, |s| s.dy.max(0.0) + 3.0 * s.blur.max(0.0))
}

fn circle(cx: &mut BuildCx, pull: &Rc<Pull>, source: ThemeSource) -> ElementId {
    let circle = cx.element();
    cx.set_pass_through(circle, true);
    cx.bind_layout(circle, || LayoutStyle {
        width: Dimension::Dp(CIRCLE_DP),
        height: Dimension::Dp(CIRCLE_DP),
        shrink: 0.0,
        align_items: Align::Center,
        justify: Justify::Center,
        ..LayoutStyle::default()
    });
    cx.bind_visual(circle, move || {
        raised_sheet(source).radii([CIRCLE_DP / 2.0; 4])
    });
    let (refreshing, place, label) = (pull.refreshing, pull.place, Rc::clone(&pull.label));
    cx.bind_children(circle, move |cx| {
        let mark = if refreshing.get() {
            let label = Rc::clone(&label);
            spinner().size(SPINNER_DP).label(move || label()).build(cx)
        } else {
            arrow(cx, place, source)
        };
        cx.set_pass_through(mark, true);
        vec![mark]
    });
    circle
}

/// Muted until a release would refresh.
fn arrow(cx: &mut BuildCx, place: Signal<f32>, source: ThemeSource) -> ElementId {
    let arrow = cx.canvas(square(ARROW_DP), move |p| {
        // Untracked, to keep each frame of a pull off the heap. The window moves in the same frame,
        // so this is painted again anyway.
        let place = place.get_untracked();
        let (colors, share) = (source.get().colors, place / REFRESH_TRIGGER_DP);
        let ink = if share >= 1.0 {
            colors.primary
        } else {
            colors.on_surface_muted
        };
        draw_arrow(p, share, ink);
    });
    cx.bind_semantics(arrow, hidden);
    arrow
}

/// Draws the arrow of a pull that is `share` of the way to the trigger, as Material 3's
/// `CircularArrowProgressIndicator`: an arc that grows and turns, with a head at its end.
fn draw_arrow(p: &mut Painter<'_>, share: f32, ink: Rgba) {
    let grown = ((share.min(1.0) - ARROW_FROM) / (1.0 - ARROW_FROM)).max(0.0);
    if grown <= 0.0 {
        return;
    }
    // Past the trigger `share` goes on, slowed down by `place_of`.
    let turned = (-0.25 + 0.4 * grown + (share - 1.0).max(0.0)) * 0.5;
    let (start, end) = (turned, turned + grown * MAX_ARC);
    let (w, h) = p.size();
    // A point `out` dp from the middle and `on` dp clockwise from there, at `turn` of the ring.
    let at = |turn: f32, out: f32, on: f32| {
        let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
        (
            w / 2.0 + out * cos - on * sin,
            h / 2.0 + out * sin + on * cos,
        )
    };
    let mut arc = [(0.0, 0.0); ARC_PIECES + 1];
    for (i, point) in arc.iter_mut().enumerate() {
        let turn = start + (end - start) * i as f32 / ARC_PIECES as f32;
        *point = at(turn, ARC_RADIUS_DP, 0.0);
    }
    p.polyline(&arc, STROKE_DP, ink);
    let (half, long) = (HEAD_DP.0 / 2.0 * grown, HEAD_DP.1 * grown);
    let head = [
        at(end, ARC_RADIUS_DP - half, -STROKE_DP),
        at(end, ARC_RADIUS_DP, long - STROKE_DP),
        at(end, ARC_RADIUS_DP + half, -STROKE_DP),
    ];
    p.polyline(&head, STROKE_DP, ink);
}
