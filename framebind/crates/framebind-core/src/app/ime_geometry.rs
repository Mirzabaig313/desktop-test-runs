//! [`App::ime_rect`] and [`App::ime_offset_at`]: where the focused field's text is on the
//! screen, for a keyboard that places its candidate window and caret by it. A field that holds
//! a secret answers geometry that does not depend on its text.

use super::App;
use crate::element::ElementId;
use crate::reactive::untrack;

impl App {
    /// The box of the UTF-16 range `start..end` of the focused field's text, in physical window
    /// px as `[x, y, width, height]`, as the last paint drew it, with every transform on the
    /// way and the app's scale. The range's part on its first line: when it runs on to later
    /// lines, the box ends where the first line does. An empty range gives the caret's box.
    /// Offsets past the text are held to it.
    ///
    /// `None` without a focused field the keyboard was started for, before the field's first
    /// paint, while it is not painted (scrolled out of its clip), and for an `end` before
    /// `start`.
    ///
    /// **A secret answers `[0, y, 0, height]`,** the same for any text and any range (the
    /// field is a secret when its config's kind holds one or its buffer is one, as
    /// [`App::ime_text`] decides). `y` is the top of the field's border box and `height` its
    /// height, in window px. The width is 0 and `x` is the window's left edge, because a
    /// field's box can follow its text's width: a field in a row, or one a column centres or
    /// aligns to the end, is as wide as its text and its `x` moves with that width. The height
    /// of a one-line field is its padding and one line of text (or its minimum height), so it
    /// does not depend on the text, and a secret is always one line to the keyboard (see
    /// [`App::input_config`]). Layout does not force a secret onto one line: a hand-built
    /// secret field that wraps answers a height that follows its text, and every secret widget
    /// of `framebind-widgets` is one line. Nothing else in the answer depends on the text. A
    /// candidate window or a caret query then lands at the left edge of the field's row, which
    /// costs nothing on iOS, where a secure field has none.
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

    /// The UTF-16 offset in the focused field's text nearest to the window point (`x_px`,
    /// `y_px`), in physical px, as the last paint drew it: the line under `y_px`, the nearest
    /// caret stop on it.
    ///
    /// `None` for a point that is not finite, without a focused field the keyboard was started
    /// for, and before or while the field is not painted.
    ///
    /// **A secret answers the end of its selection,** whatever the point is: the length
    /// [`App::ime_text`] already gives as bullets, so no caret position of a password leaves.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn ime_offset_at(&self, x_px: f32, y_px: f32) -> Option<usize> {
        if !(x_px.is_finite() && y_px.is_finite()) {
            return None;
        }
        let (field, input) = self.keyboard_input()?;
        let buffer = input.buffer;
        if self.is_secret_input(&input) {
            // Painted is the field's own paint, the element `ime_rect` answers from.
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

    /// What a secret field answers `ime_rect`: `[0, y, 0, height]` in physical window px, from
    /// the field's last paint and layout, or `None` while it is not painted.
    fn secret_rect(&self, field: ElementId) -> Option<[f32; 4]> {
        let place = *self.placements.get(&field)?;
        let tree = self.tree.borrow();
        let frame = tree.layout.frame(tree.elements.get(field)?.node);
        let (scale, zoom) = (tree.scale, place.zoom);
        Some([0.0, place.origin.1 * scale, 0.0, zoom * frame.h * scale])
    }
}
