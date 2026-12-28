//! The segmented control's thumb: a canvas behind the segments.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    Animated, BuildCx, Easing, ElementId, PaintRect, Painter, SpringConfig, Tween, effect, spring,
    tween,
};

use super::Shared;
use crate::containers::fill_parent;
use crate::theme::Theme;

/// Comes to rest in about 220 ms.
const SLIDE: SpringConfig = SpringConfig::new(2000.0, 0.85);

/// For reduce motion.
const REDUCED_SLIDE: Tween = Tween::new(120, Easing::EaseOut);

/// The corner radii of the track and of the thumb. The thumb's is smaller by the inset, so the two
/// are concentric.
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

/// The chosen index, or the last one while none is chosen.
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

/// The canvas fills the track, which cuts the thumb's shadow at its edge. It draws nothing while no
/// segment is chosen. The paint reads the position, so a new choice rebuilds nothing.
pub(super) fn canvas(cx: &mut BuildCx, shared: &Shared) -> ElementId {
    let target = Rc::new(target_of(shared));
    let slide = spring(shared_target(&target), SLIDE);
    let reduced = tween(shared_target(&target), REDUCED_SLIDE);
    let reduce_motion = cx.env().reduce_motion;
    // The slide that is not in use follows its target at once and asks for no frames.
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
    let thumb = cx.canvas(fill_parent(), move |p| {
        if selected() >= count {
            return;
        }
        let at = position(reduce_motion.get(), slide, reduced);
        let theme = source.get();
        let style = theme.controls.segmented;
        // The track grows with large text.
        let (width, height) = p.size();
        let inner = width - 2.0 * style.padding();
        let gaps = style.gap * (count - 1) as f32;
        let each = (inner - gaps) / count as f32;
        let rect = PaintRect::new(
            style.padding() + at * (each + style.gap),
            style.padding(),
            each,
            (height - 2.0 * style.padding()).max(0.0),
        );
        draw_thumb(p, &theme, rect);
    });
    // The touches belong to the segments.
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

/// The shadow, the fill, then the line.
fn draw_thumb(p: &mut Painter<'_>, theme: &Theme, rect: PaintRect) {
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
