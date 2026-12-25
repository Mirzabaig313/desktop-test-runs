//! The slider's drawing: the track with its part up to the thumb, and the thumb with its hover
//! halo and its shadow.

use framebind_core::{PaintRect, Painter};

use crate::control_styles::SliderStyle;
use crate::theme::{ColorRole, Theme, faded};

/// How far the hover halo reaches past the thumb at rest on each side, in dp (proposed: the
/// design draws no slider).
const HALO_DP: f32 = 6.0;

/// How many sigmas of its blur a shadow draws at most past its shape.
const SHADOW_SIGMAS: f32 = 3.0;

/// What the thumb shows: pressed or dragged, and how strongly it is under the pointer, 0 to 1.
#[derive(Clone, Copy, Debug)]
pub(super) struct ThumbState {
    pub(super) pressed: bool,
    pub(super) hover: f32,
}

/// How far the thumb's centre travels on a slider `width` dp wide: from half a thumb in from the
/// start to half a thumb in from the end.
pub(super) fn travel(style: &SliderStyle, width: f32) -> f32 {
    (width - style.thumb_width).max(0.0)
}

/// How far anything drawn around the thumb reaches past the thumb at rest, in dp on any side:
/// the halo, or the pressed thumb with its shadow.
pub(super) fn overhang(style: &SliderStyle) -> f32 {
    let shadow = style
        .thumb_shadow
        .map_or(0.0, |s| s.dy.abs() + SHADOW_SIGMAS * s.blur);
    HALO_DP.max(growth(style).max(0.0) / 2.0 + shadow)
}

/// How much taller and wider the thumb is while pressed.
fn growth(style: &SliderStyle) -> f32 {
    style.thumb_pressed_height - style.thumb_height
}

/// The track in the slider's box: across the whole width in the style's `track_role`, and up to
/// the thumb's centre, with the thumb at `at` (0 at the minimum, 1 at the maximum), in
/// `ControlAccent`.
pub(super) fn paint_track(p: &mut Painter<'_>, theme: &Theme, at: f32) {
    let style = theme.controls.slider;
    let (width, height) = p.size();
    let centre = style.thumb_width / 2.0 + at * travel(&style, width);
    let top = (height - style.track_height) / 2.0;
    for (end, role) in [
        (width, style.track_role),
        (centre, ColorRole::ControlAccent),
    ] {
        p.fill_rect(
            PaintRect::new(0.0, top, end, style.track_height),
            [style.track_height / 2.0; 4],
            theme.colors.get(role),
        );
    }
}

/// The thumb in the middle of its box: the halo in `AccentTint` under the pointer, then the
/// shadow and the thumb. Pressed, it grows by `thumb_pressed_height - thumb_height` in both
/// directions.
pub(super) fn paint_thumb(p: &mut Painter<'_>, theme: &Theme, state: ThumbState) {
    let style = theme.controls.slider;
    let colors = &theme.colors;
    let (width, height) = p.size();
    let centred = |w: f32, h: f32| PaintRect::new((width - w) / 2.0, (height - h) / 2.0, w, h);
    if state.hover > 0.0 {
        let side = style.thumb_height + 2.0 * HALO_DP;
        p.fill_rect(
            centred(side, side),
            [side / 2.0; 4],
            faded(colors.accent_tint, state.hover),
        );
    }
    let grow = if state.pressed { growth(&style) } else { 0.0 };
    let (w, h) = (style.thumb_width + grow, style.thumb_height + grow);
    let thumb = centred(w, h);
    if let Some(shadow) = style.thumb_shadow.filter(|s| s.color.3 > 0) {
        p.shadow(thumb, h / 2.0, shadow);
    }
    p.fill_rect(thumb, [h / 2.0; 4], colors.get(style.thumb_role));
}
