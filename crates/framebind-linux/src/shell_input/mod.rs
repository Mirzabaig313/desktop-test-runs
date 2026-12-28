//! The input state that the Linux shell keeps beside the driver: pointer and touches (`seat`), the
//! keyboard and the input method's text input.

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

/// Shift+Insert, Ctrl+Insert and Shift+Delete are clipboard keys, and a character with Alt is a
/// shortcut.
pub(crate) const FIELD_KEYS: FieldKeyRules = FieldKeyRules::new()
    .with_clipboard_keys(true)
    .with_alt_shortcuts(true);

/// The input state of one window.
#[derive(Default)]
pub(crate) struct LinuxInput {
    seat: SeatInput,
    keyboard: KeyboardInput,
    text_input: TextInput,
    /// The app's clipboard requests and the clip it offers.
    pub(crate) clipboard: Clipboard,
}

impl ShellInput for LinuxInput {
    /// The keyboard goes first: a dead key must end before the presses do.
    fn end(&mut self, core: &mut HostCore) -> bool {
        let mut wanted = None;
        self.keyboard.end(core, &mut wanted);
        self.seat.end(core, &mut self.keyboard, &mut wanted);
        self.after_app_call(core) | wanted.unwrap_or(false)
    }

    /// Handles what the app asked for during the call: the text input and the clipboard take their
    /// requests, and the rest is dropped so the queue does not grow.
    ///
    /// A paste goes to the element that has the focus at that moment. Does not allocate when
    /// nothing is queued and no caret has to be measured.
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
