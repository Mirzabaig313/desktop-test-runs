//! The segmented control's thumb: a canvas under the segments that draws the thumb at an
//! animated position.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Animated, BuildCx, Easing, ElementId, LayoutStyle, Offsets, PaintRect, Position, SpringConfig,
    Tween, effect, spring, tween,
};

use super::Shared;
use crate::theme::Theme;

/// The spring that slides the thumb: damping 0.85, and a stiffness that brings it to rest in
/// about 220 ms by the animation clock's own measure of rest.
const SLIDE: SpringConfig = SpringConfig::new(2000.0, 0.85);

/// The slide while the user asked for less motion: 120 ms, no overshoot.
const REDUCED_SLIDE: Tween = Tween::new(120.0, Easing::EaseOut);

/// The track's and the thumb's corner radius in dp: the look's button radius limited to half
/// the height, and the thumb's the track's less the inset, so the two stay concentric.
pub(super) fn radii(theme: &Theme) -> (f32, f32) {
    let style = theme.controls.segmented;
    let track = theme
        .controls
        .button_shape
        .radius()
        .min(style.track_height / 2.0);
    let thumb = (track - style.thumb_inset).clamp(0.0, style.thumb_height() / 2.0);
    (track, thumb)
}

/// The index the thumb rests under: the chosen segment, or where it was last while none is.
fn target_of(shared: &Shared) -> impl Fn() -> f32 + 'static + use<> {
    let (selected, count) = (Rc::clone(&shared.selected), shared.count);
    let last = Rc::new(Cell::new(0.0_f32));
    move || {
        let index = selected();
        if index < count {
            last.set(index as f32);
        }
        last.get()
    }
}

/// The canvas behind the segments, filling the track (a canvas draws inside its own box, so the
/// thumb's shadow is cut at the track's edge). It draws the thumb under the chosen segment with the look's
/// lift, and nothing while no segment is chosen. The position is a spring, or a 120 ms tween
/// while reduce motion is on; the paint reads whichever applies, so neither a change of the
/// setting nor of the choice rebuilds anything, and a settled thumb asks for no frame.
pub(super) fn canvas(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let target = Rc::new(target_of(shared));
    let slide = spring(shared_target(&target), SLIDE);
    let reduced = tween(shared_target(&target), REDUCED_SLIDE);
    let reduce_motion = cx.env().reduce_motion;
    // Only the slide in use moves: the other one follows its target at once, so it asks for no
    // frames.
    let follow = Rc::clone(&target);
    effect(move || {
        follow();
        if reduce_motion.get() {
            slide.snap_to_target();
        } else {
            reduced.snap_to_target();
        }
    });
    let (source, selected, count) = (shared.source, Rc::clone(&shared.selected), shared.count);
    let edge = Some(0.0);
    let style = LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            top: edge,
            end: edge,
            bottom: edge,
            start: edge,
        },
        ..LayoutStyle::default()
    };
    let thumb = cx.canvas(style, move |p| {
        if selected() >= count {
            return;
        }
        let at = position(reduce_motion.get(), slide, reduced);
        let theme = source.get();
        let style = theme.controls.segmented;
        let (width, _) = p.size();
        let inner = width - 2.0 * style.padding();
        let gaps = style.gap * (count - 1) as f32;
        let each = (inner - gaps) / count as f32;
        let rect = PaintRect::new(
            style.padding() + at * (each + style.gap),
            style.padding(),
            each,
            style.thumb_height(),
        );
        draw_thumb(p, &theme, rect);
    });
    // The canvas only draws: its box must not take the touches the segments' hit areas reach.
    cx.set_pass_through(thumb, true);
    thumb
}

fn shared_target(target: &Rc<impl Fn() -> f32 + 'static>) -> impl Fn() -> f32 + 'static {
    let target = Rc::clone(target);
    move || target()
}

fn position(reduce_motion: bool, slide: Animated, reduced: Animated) -> f32 {
    if reduce_motion {
        reduced.get()
    } else {
        slide.get()
    }
}

/// The lift's shadow first, then the thumb's fill, then its line.
fn draw_thumb(p: &mut framebind_core::Painter<'_>, theme: &Theme, rect: PaintRect) {
    let radius = radii(theme).1;
    let lift = theme.levels.lift;
    if let Some(shadow) = lift.shadow {
        p.shadow(rect, radius, shadow);
    }
    p.fill_rect(rect, [radius; 4], theme.colors.segment_thumb);
    if let Some((width, role)) = lift.line {
        p.stroke_rect(rect, [radius; 4], width, theme.colors.get(role));
    }
}
