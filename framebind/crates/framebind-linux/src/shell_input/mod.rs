//! The Linux shell's input over the window, beside the driver ([`ShellInput`]): the seat's
//! pointer and touches (`seat`) and the keyboard (`keyboard`), with the calls their steps make on
//! the app's core. The shell hands their events to the driver through [`seat::SeatEvents`] and
//! [`keyboard::KeyboardEvents`].

use framebind_core::FieldKeyRules;
use framebind_host::host::HostCore;

use framebind_host::driver::ShellInput;
use keyboard::KeyboardInput;
use seat::SeatInput;

pub(crate) mod keyboard;
pub(crate) mod seat;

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

    fn after_app_call(&mut self, core: &mut HostCore) -> bool {
        self.keyboard.after_app_call(core)
    }

    fn is_repeating(&self) -> bool {
        self.keyboard.is_repeating()
    }
}
