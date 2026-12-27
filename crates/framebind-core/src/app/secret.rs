//! A text input of a secret kind over a plain buffer: the app made it with `EditBuffer::new`
//! instead of `EditBuffer::new_secret`, so the buffer does not wipe its bytes. The app turns the
//! buffer secret itself, so the one-secret rule holds: the kind and the buffer agree.

use super::App;
use crate::reactive::untrack;
use crate::text_input::{InputConfig, InputKind, TextInputSlot};
use framebind_text::EditBuffer;

impl App {
    /// Whether the last frame painted a secret, so that the screen may show one: a text input that holds
    /// one ([`InputKind::holds_secret`](crate::InputKind::holds_secret)), masked or revealed, what
    /// [`BuildCx::mark_secret`](crate::BuildCx::mark_secret) marked, or text in a
    /// [`TextStyle::sensitive`](crate::TextStyle) style, each where any of it is inside its clip. A
    /// masked field counts: its dots tell the length, and what else its widget draws is not known here.
    ///
    /// It is what the paint noted, so asking costs nothing, and a page at rest does no work for it. A
    /// change that no frame has drawn yet is not in it: ask again after the frame. A secret counts from
    /// the paint that meets it, and is gone only once a frame without it is handed over ([`App::frame`]
    /// returned it): a frame that a panic took leaves the answer as it leaves the screen. So does a wipe.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn shows_secret(&self) -> bool {
        self.walk.shows_secret()
    }

    /// Whether `input` is a secret to the keyboard: its config says so or its buffer is a
    /// secret one ([`InputConfig::for_keyboard`]). What a secret field hands the keyboard is
    /// keyed on this, so a secret field over a plain buffer, and a plain field over a secret
    /// buffer, both answer bullets. A secret is one line to the keyboard, whatever its config
    /// says (see [`App::input_config`]).
    pub(super) fn is_secret_input(&self, input: &TextInputSlot) -> bool {
        matches!(self.keyboard_config(input).kind, InputKind::Secret { .. })
    }

    /// `input`'s config as the keyboard is told it ([`InputConfig::for_keyboard`]).
    pub(super) fn keyboard_config(&self, input: &TextInputSlot) -> InputConfig {
        let buffer = input.buffer;
        self.rt.enter(|| {
            let config = untrack(|| (input.config)());
            let secret = untrack(|| buffer.try_with(EditBuffer::is_secret)) == Some(true);
            config.for_keyboard(secret)
        })
    }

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
