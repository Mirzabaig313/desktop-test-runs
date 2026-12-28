//! Draws the slider's track and thumb.

use framebind_core::{PaintRect, Painter};

use crate::control_styles::SliderStyle;
use crate::theme::{ColorRole, Theme, faded};

/// How far the hover halo reaches past the resting thumb.
const HALO_DP: f32 = 6.0;

/// How far a shadow reaches past its shape, in sigmas of its blur.
const SHADOW_SIGMAS: f32 = 3.0;

/// `hover` is a strength from 0 to 1.
#[derive(Clone, Copy, Debug)]
pub(super) struct ThumbState {
    pub(super) pressed: bool,
    pub(super) hover: f32,
}

/// How far the thumb's centre can move on a slider `width` dp wide.
pub(super) fn travel(style: &SliderStyle, width: f32) -> f32 {
    (width - style.thumb_width).max(0.0)
}

/// How far the halo or the pressed thumb with its shadow reaches past the resting thumb, in dp.
pub(super) fn overhang(style: &SliderStyle) -> f32 {
    let shadow = style
        .thumb_shadow
        .map_or(0.0, |s| s.dy.abs() + SHADOW_SIGMAS * s.blur);
    HALO_DP.max(growth(style).max(0.0) / 2.0 + shadow)
}

/// How much larger the thumb is while pressed.
fn growth(style: &SliderStyle) -> f32 {
    style.thumb_pressed_height - style.thumb_height
}

/// `at` is the thumb's place, 0 at the minimum and 1 at the maximum.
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

/// The halo, the shadow and the thumb, in the middle of the canvas.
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
