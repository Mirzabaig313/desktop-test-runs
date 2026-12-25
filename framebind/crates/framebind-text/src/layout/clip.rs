//! Which lines of a text, and which glyphs of a line, can show inside the scene's clip.

use framebind_render::geometry::Rect;
use framebind_render::scene::NO_CLIP;

use super::Zoom;
use crate::wrap::TextLine;

/// How far, in font sizes, a glyph's ink may reach from the pen positions of its line (and from
/// the line's start and width) and still be drawn while those lie outside the clip: room for
/// accents, swashes and tall scripts.
pub(super) const CLIP_MARGIN_EM: f32 = 4.0;

/// The part of a line that can show.
#[derive(Clone, Copy)]
pub(super) enum ShownPart {
    None,
    All,
    /// The glyphs whose pen is in this box.
    Within(Pens),
}

/// The pen positions, before the zoom, of the glyphs that can show inside a clip.
#[derive(Clone, Copy)]
pub(super) struct Pens {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl Pens {
    /// Those at most `margin` outside `clip`, for a text drawn at `zoom`.
    fn of(clip: Rect, margin: f32, zoom: Option<Zoom>) -> Self {
        let (anchor, scale) = zoom.map_or(((0.0, 0.0), 1.0), |z| (z.anchor, z.scale));
        let x = |edge: f32| (edge - anchor.0) / scale;
        let y = |edge: f32| (edge - anchor.1) / scale;
        Pens {
            left: x(clip.x) - margin,
            right: x(clip.x + clip.w) + margin,
            top: y(clip.y) - margin,
            bottom: y(clip.y + clip.h) + margin,
        }
    }

    /// Whether a glyph with its pen at (`x`, `y`) is outside. Never for a number that is not
    /// finite.
    pub(super) fn leaves_out(self, x: f32, y: f32) -> bool {
        x < self.left || x > self.right || y < self.top || y > self.bottom
    }
}

/// What of `line`, placed as [`TextPainter::push_glyphs`](super::TextPainter::push_glyphs) places
/// it, can show inside `clip`: all of it with no clip, or for a box that is not finite.
pub(super) fn shown_part(
    clip: Rect,
    line: &TextLine,
    origin: (f32, f32),
    px: f32,
    zoom: Option<Zoom>,
) -> ShownPart {
    if clip == NO_CLIP {
        return ShownPart::All;
    }
    // The pen positions bound the line, not its width alone: kerning and mark offsets move
    // glyphs before its start, above and below its baseline. The width covers the last
    // glyph's advance.
    let (mut left, mut right, mut top, mut bottom) = (0.0_f32, line.width, 0.0_f32, 0.0_f32);
    for g in &line.glyphs {
        left = left.min(g.x);
        right = right.max(g.x);
        top = top.min(g.y);
        bottom = bottom.max(g.y);
    }
    // One pixel more, as `push_glyphs` floors the pen to a whole pixel.
    let margin = CLIP_MARGIN_EM * px + 1.0;
    let area = Rect {
        x: origin.0 + left - margin,
        y: origin.1 + top - margin,
        w: right - left + 2.0 * margin,
        h: bottom - top + 2.0 * margin,
    };
    let area = zoom.map_or(area, |z| z.apply(area));
    let (end_x, end_y) = (area.x + area.w, area.y + area.h);
    if ![area.x, area.y, end_x, end_y].iter().all(|v| v.is_finite()) {
        return ShownPart::All;
    }
    if end_x <= clip.x || end_y <= clip.y || area.x >= clip.x + clip.w || area.y >= clip.y + clip.h
    {
        return ShownPart::None;
    }
    let pens = Pens::of(clip, margin, zoom);
    let is_within = !pens.leaves_out(origin.0 + left, origin.1 + top)
        && !pens.leaves_out(origin.0 + right, origin.1 + bottom);
    if is_within {
        ShownPart::All
    } else {
        ShownPart::Within(pens)
    }
}
