//! Where the field's text is: the scroll that follows the caret, and the mapping between the box
//! and the text.

use framebind_core::{
    BuildCx, Dimension, Direction, EditGeometry, LayoutFrame, LayoutStyle, Signal, effect, memo,
};

use super::{CARET_INSET, CARET_WIDTH, Parts};

/// The scroll that shows `start..start + len` with `margin` to spare, moving as little as possible
/// from `old`.
fn follow(old: f32, start: f32, len: f32, view: f32, end: f32, margin: f32) -> f32 {
    let margin = margin.min(((view - len) / 2.0).max(0.0));
    let mut s = old;
    if start - margin < s {
        s = start - margin;
    }
    if start + len + margin > s + view {
        s = start + len + margin - view;
    }
    let s = s.clamp(0.0, (end - view).max(0.0));
    if s.is_finite() { s } else { 0.0 }
}

/// Maps points between the field's box and its text, both in local dp.
#[derive(Clone, Copy)]
pub(crate) struct TextPlace {
    pub(super) viewport: Signal<LayoutFrame>,
    pub(super) text: Signal<LayoutFrame>,
    pub(super) scroll: Signal<f32>,
    pub(super) multiline: bool,
}

impl TextPlace {
    /// As x and y.
    fn scrolled(self, s: f32) -> (f32, f32) {
        if self.multiline { (0.0, s) } else { (s, 0.0) }
    }

    /// From the box to the text. Untracked.
    pub(crate) fn to_text(self, x: f32, y: f32) -> (f32, f32) {
        let (v, t) = (self.viewport.get_untracked(), self.text.get_untracked());
        let (sx, sy) = self.scrolled(self.scroll.get_untracked());
        (x - v.x - t.x + sx, y - v.y - t.y + sy)
    }

    /// From the text to the box. Tracked.
    pub(crate) fn to_field(self, x: f32, y: f32) -> (f32, f32) {
        let (v, t) = (self.viewport.get(), self.text.get());
        let (sx, sy) = self.scrolled(self.scroll.get());
        (x + v.x + t.x - sx, y + v.y + t.y - sy)
    }

    /// Whether a point of the text is inside the viewport, within 1 dp for rounding. Tracked.
    pub(crate) fn shows(self, x: f32, y: f32) -> bool {
        let v = self.viewport.get();
        let (x, y) = self.to_field(x, y);
        (v.x - 1.0..=v.x + v.w + 1.0).contains(&x) && (v.y - 1.0..=v.y + v.h + 1.0).contains(&y)
    }
}

/// `lines` is the least and the greatest height of a multiline field, in lines.
pub(super) fn size_viewport(
    cx: &mut BuildCx,
    p: Parts,
    geometry: Signal<EditGeometry>,
    lines: Option<(u32, Option<u32>)>,
) {
    let Parts {
        viewport,
        multiline,
        source,
        font_scale,
        ..
    } = p;
    // The height of a line in the last paint, with the font scale of that paint. Before the first
    // paint, and in the frame after the font scale changes, the height comes from the type scale
    // instead.
    let painted_line = memo(move || (geometry.get().line_height, font_scale.get_untracked()));
    cx.bind_layout(viewport, move || {
        let scale = font_scale.get();
        let line = match painted_line.get() {
            (l, at) if l > 0.0 && at == scale => l,
            _ => {
                let body = source.get().type_scale.body;
                body.size * body.line_height * scale
            }
        };
        let (min_height, max_height) = match lines {
            Some((min, max)) => (
                Dimension::Dp(min as f32 * line),
                max.map_or(Dimension::Auto, |m| Dimension::Dp(m as f32 * line)),
            ),
            None => (Dimension::Auto, Dimension::Auto),
        };
        LayoutStyle {
            // A row does not limit its child's width, so a single line never wraps.
            direction: if multiline {
                Direction::Column
            } else {
                Direction::Row
            },
            // The basis is the content and not 0. A box that is measured before its width is known
            // would otherwise wrap the text at width 0.
            grow: 1.0,
            shrink: 1.0,
            min_width: Dimension::Dp(0.0),
            min_height,
            max_height,
            ..LayoutStyle::default()
        }
    });
}

/// Scrolls the text after the caret, and returns the frames of the viewport and the text.
pub(super) fn follow_caret(
    cx: &mut BuildCx,
    p: Parts,
    geometry: Signal<EditGeometry>,
) -> (Signal<LayoutFrame>, Signal<LayoutFrame>) {
    let Parts {
        viewport,
        text,
        scroll,
        multiline,
        ..
    } = p;
    let (viewport_frame, text_frame) = (cx.frame_signal(viewport), cx.frame_signal(text));
    effect(move || {
        let g = geometry.get();
        let (v, t) = (viewport_frame.get(), text_frame.get());
        let old = scroll.get_untracked();
        let new = if multiline {
            follow(old, t.y + g.caret[1], g.caret[3], v.h, t.y + t.h, 0.0)
        } else {
            let end = t.x + g.content_width + CARET_WIDTH + CARET_INSET;
            follow(old, t.x + g.caret[0], CARET_WIDTH, v.w, end, CARET_INSET)
        };
        if new.to_bits() != old.to_bits() {
            scroll.set(new);
        }
    });
    (viewport_frame, text_frame)
}
