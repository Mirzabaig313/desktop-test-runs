//! Whether the screen shows a secret, and text inputs of a secret kind over a plain buffer. The app
//! turns such a buffer secret, so that it wipes its bytes.

use super::App;
use crate::reactive::untrack;
use crate::text_input::TextInputSlot;
use framebind_text::EditBuffer;

impl App {
    /// Whether the last frame painted a secret: a text input that holds one
    /// ([`InputKind::holds_secret`](crate::InputKind::holds_secret)), masked or revealed, an
    /// element marked with [`BuildCx::mark_secret`](crate::BuildCx::mark_secret), or text in a
    /// [`TextStyle::sensitive`](crate::TextStyle) style. A masked field counts, since its dots show
    /// the length. A secret hidden for a capture ([`App::set_screen_captured`]) does not.
    ///
    /// It describes the last painted frame, so ask again after a change is drawn. A secret counts
    /// from the paint that meets it until [`App::frame`] has returned a frame without it.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn shows_secret(&self) -> bool {
        self.walk.shows_secret()
    }

    /// Makes `input`'s buffer secret when the input's kind holds a secret and the buffer is plain.
    /// Returns whether it wrote the buffer, whose effects then need a flush.
    ///
    /// Runs when a field takes the keyboard or its value changes, and before every edit and cut, so
    /// a plain value the app wrote since the last flush is secret before its bytes change.
    pub(super) fn secure_buffer(&self, input: &TextInputSlot) -> bool {
        let buffer = input.buffer;
        self.rt.enter(|| {
            if untrack(|| buffer.try_with(EditBuffer::is_secret)) != Some(false) {
                return false;
            }
            if !untrack(|| (input.config)()).kind.holds_secret(false) {
                return false;
            }
            buffer.update(EditBuffer::make_secret);
            true
        })
    }
}
