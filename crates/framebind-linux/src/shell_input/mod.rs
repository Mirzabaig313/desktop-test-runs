//! The Linux shell's input over the window, beside the driver ([`ShellInput`]): the seat's
//! pointer and touches (`seat`), the keyboard (`keyboard`) and the input method's text input
//! (`text_input`), with the calls their steps make on the app's core, and the app's requests,
//! taken after every call into it: the text input and the clipboard keep their own, and every
//! other one is let go of. The shell hands their events to the driver through
//! [`seat::SeatEvents`], [`keyboard::KeyboardEvents`] and [`text_input::TextInputEvents`], and
//! carries out the clipboard's decisions itself.

use framebind_core::{FieldKeyRules, PlatformRequest};
use framebind_host::host::HostCore;

use crate::wayland::clipboard::Clipboard;
use framebind_host::driver::{ShellInput, drop_request};
use keyboard::KeyboardInput;
use seat::SeatInput;
use text_input::TextInput;

pub(crate) mod keyboard;
pub(crate) mod seat;
pub(crate) mod text_input;

#[cfg(test)]
mod tests;

/// What keys do in a field on Linux: Shift+Insert, Ctrl+Insert and Shift+Delete are clipboard
/// keys, and a character with Alt held is a shortcut.
pub(crate) const FIELD_KEYS: FieldKeyRules = FieldKeyRules::new()
    .with_clipboard_keys(true)
    .with_alt_shortcuts(true);

/// What the Linux shell keeps of the window's input.
#[derive(Default)]
pub(crate) struct LinuxInput {
    seat: SeatInput,
    keyboard: KeyboardInput,
    text_input: TextInput,
    /// The app's clipboard requests and our clip (`crate::wayland::clipboard`).
    pub(crate) clipboard: Clipboard,
}

impl ShellInput for LinuxInput {
    /// Ends the held key and the dead key, then the presses and the scroll, then does what
    /// follows a call into the app.
    fn end(&mut self, core: &mut HostCore) -> bool {
        let mut wanted = None;
        self.keyboard.end(core, &mut wanted);
        self.seat.end(core, &mut self.keyboard, &mut wanted);
        self.after_app_call(core) | wanted.unwrap_or(false)
    }

    /// The keyboard's step, then the app's requests, each in one pass: the text input takes its
    /// own, then the clipboard (a paste is for the element that has the focus as the app asks for
    /// it), and every other one is let go of, so none piles up; then the text input's step after
    /// a frame. No heap operation when none is queued and no caret waits to be measured.
    fn after_app_call(&mut self, core: &mut HostCore) -> bool {
        let mut wanted = self.keyboard.after_app_call(core);
        while let Some((request, _)) = core.next_request() {
            let Some(other) = self.text_input.request(core, request, &mut wanted) else {
                continue;
            };
            let paste = matches!(other, PlatformRequest::Paste);
            let focused = if paste { core.focused_element() } else { None };
            if let Some(other) = self.clipboard.take(other, focused) {
                drop_request(other);
            }
        }
        self.text_input.after_frame(core);
        wanted
    }

    fn is_repeating(&self) -> bool {
        self.keyboard.is_repeating()
    }
}
