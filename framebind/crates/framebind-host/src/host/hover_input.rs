//! A pointer over the window with no button down, and the cursor to show for it.

use framebind_core::Cursor;

use super::HostCore;

impl HostCore {
    /// Moves the pointer to a position in physical px (`App::hover`). Returns true if a frame is
    /// wanted. A position that is not finite is ignored.
    ///
    /// Hover and touches share the last event time ([`touch_time`](super::touch_time)), so the app
    /// never sees time go back.
    pub fn hover(&mut self, x_px: f32, y_px: f32, time_ns: i64) -> bool {
        if !(x_px.is_finite() && y_px.is_finite()) {
            return false;
        }
        let time_ns = self.take_event_time(time_ns);
        let wanted = self.app.hover(x_px, y_px, time_ns);
        self.frame_due |= wanted;
        wanted
    }

    /// The pointer left the window (`App::hover_end`). Returns true if a frame is wanted.
    pub fn hover_end(&mut self) -> bool {
        let wanted = self.app.hover_end();
        self.frame_due |= wanted;
        wanted
    }

    /// The cursor for the element under the pointer. Read it after each hover and each frame, since
    /// a layout change can move what is under a resting pointer.
    pub fn cursor(&self) -> Cursor {
        self.app.cursor()
    }
}
