//! Where the field's text is: the scroll that follows the caret, and the mapping between the
//! field's box and its text.

use framebind_core::{
    BuildCx, Dimension, Direction, EditGeometry, LayoutFrame, LayoutStyle, Signal, effect, memo,
};

use super::{CARET_INSET, CARET_WIDTH, Parts};

/// The scroll that shows `start..start + len` with `margin` to spare inside a `view` long
/// window, moving as little as possible from `old`, within `0..=end - view`.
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

/// Maps points between the field's box and its text (both local dp), through the viewport's
/// frame, the text's frame and the scroll.
#[derive(Clone, Copy)]
pub(crate) struct TextPlace {
    pub(super) viewport: Signal<LayoutFrame>,
    pub(super) text: Signal<LayoutFrame>,
    pub(super) scroll: Signal<f32>,
    pub(super) multiline: bool,
}

impl TextPlace {
    /// The scroll as a translation of the text, x and y.
    fn scrolled(self, s: f32) -> (f32, f32) {
        if self.multiline { (0.0, s) } else { (s, 0.0) }
    }

    /// Where a point in the box is in the text's local dp. Reads nothing reactively.
    pub(crate) fn to_text(self, x: f32, y: f32) -> (f32, f32) {
        let (v, t) = (self.viewport.get_untracked(), self.text.get_untracked());
        let (sx, sy) = self.scrolled(self.scroll.get_untracked());
        (x - v.x - t.x + sx, y - v.y - t.y + sy)
    }

    /// Where a point of the text shows in the box's local dp (tracked).
    pub(crate) fn to_field(self, x: f32, y: f32) -> (f32, f32) {
        let (v, t) = (self.viewport.get(), self.text.get());
        let (sx, sy) = self.scrolled(self.scroll.get());
        (x + v.x + t.x - sx, y + v.y + t.y - sy)
    }

    /// Whether a point of the text shows inside the viewport, within 1 dp for rounding
    /// (tracked).
    pub(crate) fn shows(self, x: f32, y: f32) -> bool {
        let v = self.viewport.get();
        let (x, y) = self.to_field(x, y);
        (v.x - 1.0..=v.x + v.w + 1.0).contains(&x) && (v.y - 1.0..=v.y + v.h + 1.0).contains(&y)
    }
}

/// The viewport's layout: it fills the box, and a multiline field's is `lines` (`(min, max)`
/// lines) of the text tall.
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
    // One line of the text in dp, as the last paint laid it out, with the font scale it
    // was laid out at (a geometry is published right after its paint, so the scale then
    // is the paint's). Before the first paint, and in the frame after the font scale
    // changes, the body type's line at the scale now, which is what the next paint
    // measures.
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
            // A row never limits its child's width, so one line never wraps.
            direction: if multiline {
                Direction::Column
            } else {
                Direction::Row
            },
            // Fills the box. Its basis is its content, not 0: a box measured before its
            // width is known (in a column) would otherwise wrap the text at width 0.
            grow: 1.0,
            shrink: 1.0,
            min_width: Dimension::Dp(0.0),
            min_height,
            max_height,
            ..LayoutStyle::default()
        }
    });
}

/// Scrolls the text to follow the caret, and returns the viewport's and the text's frames.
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
    // Follow the caret: sideways in one line (8 dp inside), down in several.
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
