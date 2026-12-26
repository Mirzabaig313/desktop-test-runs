//! Hover and the cursor: a pointer that is not pressed (a mouse or a trackpad over the window).
//! Its position goes to the app's hover handlers, and the app's answer, the cursor to show, is
//! read back, so a platform with a pointer draws the shape the element under it asks for.

use framebind_core::Cursor;

use super::{HostCore, touch_time};

impl HostCore {
    /// The pointer is at (`x_px`, `y_px`) in physical px from the surface's top left, with no
    /// button down (`App::hover`). Returns true when a frame is wanted: a hover handler wrote a
    /// signal. A position that is not finite is refused (false) with nothing changed, the last
    /// pointer time included.
    ///
    /// The time goes the way a touch's does ([`touch_time`]): it moves forwards, a small step back
    /// keeps the last time, a clock reset starts a new base, and a time that is not positive is no
    /// time and keeps the last one. Touches and hover share that last time, so a pointer that
    /// hovers and then presses never sends the app a time that goes back.
    pub fn hover(&mut self, x_px: f32, y_px: f32, time_ns: i64) -> bool {
        if !(x_px.is_finite() && y_px.is_finite()) {
            return false;
        }
        let time_ns = touch_time(self.last_touch_ns, time_ns);
        self.last_touch_ns = time_ns;
        let wanted = self.app.hover(x_px, y_px, time_ns);
        self.frame_due |= wanted;
        wanted
    }

    /// The pointer left the window or is gone (`App::hover_end`). Returns the app's frame-wanted
    /// state (`App::hover_end`), so it can be true when nothing was hovered while a frame is still
    /// owed.
    pub fn hover_end(&mut self) -> bool {
        let wanted = self.app.hover_end();
        self.frame_due |= wanted;
        wanted
    }

    /// The cursor the element under the pointer asks for (`App::cursor`): [`Cursor::Default`]
    /// before any hover and after [`HostCore::hover_end`]. The platform reads it after each hover
    /// and after each frame, since a layout change moves what is under a pointer that did not.
    pub fn cursor(&self) -> Cursor {
        self.app.cursor()
    }
}
