//! A text input of a secret kind over a plain buffer: the app made it with `EditBuffer::new`
//! instead of `EditBuffer::new_secret`, so the buffer does not wipe its bytes. The app turns the
//! buffer secret itself, so the one-secret rule holds: the kind and the buffer agree.

use super::App;
use crate::reactive::untrack;
use crate::text_input::TextInputSlot;
use framebind_text::EditBuffer;

impl App {
    /// Turns `input`'s buffer secret ([`EditBuffer::make_secret`]) when the input's kind holds a
    /// secret ([`InputKind::holds_secret`](crate::InputKind::holds_secret) with no buffer) and
    /// the buffer is plain. True when it wrote the buffer, so its effects need a flush.
    ///
    /// It runs when a field takes the keyboard or its value changes (the flush's
    /// [`App::report`] step), and before every edit the keyboard, a key or a paste makes
    /// ([`App::keyboard_edit`]) and before a cut's text goes ([`App::confirm_copy`]), so a
    /// plain value an app wrote since the last flush is secret before its bytes change. The
    /// buffer is read first: a secret one needs no look at the config.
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
