//! Where the focused field's text is on the screen, for a keyboard that places its candidate window
//! by it. A field that holds a secret answers geometry that does not depend on its text.

use super::App;
use crate::element::ElementId;
use crate::reactive::untrack;

impl App {
    /// The box of the UTF-16 range `start..end` of the focused field's text as last painted, in
    /// physical window px as `[x, y, width, height]`. Covers only the range's first line. An empty
    /// range gives the caret's box, and offsets past the text are clamped.
    ///
    /// `None` when no focused field has the keyboard, while the field is not painted, and when
    /// `end` is before `start`.
    ///
    /// **A secret answers `[0, y, 0, height]`** for any range, with the top and the height of the
    /// field's border box. The horizontal values are 0 because a field's box can follow its text's
    /// width. Layout does not force a secret onto one line: the height of a hand-built secret field
    /// that wraps still follows its text. The secret widgets of `framebind-widgets` are one line.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_rect(&self, start: usize, end: usize) -> Option<[f32; 4]> {
        if end < start {
            return None;
        }
        let (field, input) = self.keyboard_input()?;
        if self.is_secret_input(&input) {
            return self.secret_rect(field);
        }
        let buffer = input.buffer;
        let range = self
            .rt
            .enter(|| untrack(|| buffer.with(|b| b.byte_of_utf16(start)..b.byte_of_utf16(end))));
        let [x, y, w, h] = self.rt.enter(|| input.editable.range_box(range))?;
        let place = *self.placements.get(&input.editable.id())?;
        let (scale, zoom) = (self.tree.borrow().scale, place.zoom);
        Some([
            (place.origin.0 + zoom * x) * scale,
            (place.origin.1 + zoom * y) * scale,
            zoom * w * scale,
            zoom * h * scale,
        ])
    }

    /// The UTF-16 offset in the focused field's text nearest to a window point in physical px, as
    /// last painted.
    ///
    /// `None` for a point that is not finite, when no focused field has the keyboard, and while the
    /// field is not painted.
    ///
    /// **A secret answers the end of its selection** for any point, so no caret position of a
    /// password leaks.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_offset_at(&self, x_px: f32, y_px: f32) -> Option<usize> {
        if !(x_px.is_finite() && y_px.is_finite()) {
            return None;
        }
        let (field, input) = self.keyboard_input()?;
        let buffer = input.buffer;
        if self.is_secret_input(&input) {
            // The same element as in `ime_rect`, so both answer or neither does.
            self.placements.get(&field)?;
            return Some(
                self.rt
                    .enter(|| untrack(|| buffer.with(|b| b.selection_utf16().1))),
            );
        }
        let place = *self.placements.get(&input.editable.id())?;
        let scale = self.tree.borrow().scale;
        let (x, y) = place.local((x_px / scale, y_px / scale));
        let byte = self.rt.enter(|| input.editable.offset_at(x, y))?;
        Some(
            self.rt
                .enter(|| untrack(|| buffer.with(|b| b.utf16_of_byte(byte)))),
        )
    }

    /// What a secret field answers `ime_rect`, or `None` while it is not painted.
    fn secret_rect(&self, field: ElementId) -> Option<[f32; 4]> {
        let place = *self.placements.get(&field)?;
        let tree = self.tree.borrow();
        let frame = tree.layout.frame(tree.elements.get(field)?.node);
        let (scale, zoom) = (tree.scale, place.zoom);
        Some([0.0, place.origin.1 * scale, 0.0, zoom * frame.h * scale])
    }
}
