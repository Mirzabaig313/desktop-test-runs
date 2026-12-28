//! Key and character messages for the app. What the app does not take goes to `DefWindowProcW`, so
//! Alt+F4, Alt+Space and F10 keep their meaning.

use framebind_core::{KeyEvent, Modifiers};
use framebind_host::driver::Driver;
use framebind_host::host::AccessibilitySync;
use framebind_host::key_codes::windows_key_code;
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::WindowsInput;
use super::pointer::takes_input;
use crate::keys::route::KeyStep;
use crate::messages::key::{KeyMessage, key_place};

#[cfg(test)]
mod sent_text;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "the window answers the message, or hands it to Windows"]
pub(crate) struct KeyAnswer {
    /// The message goes no further. Otherwise it goes to `DefWindowProcW`.
    pub(crate) taken: bool,
    pub(crate) next: NextWake,
}

impl KeyAnswer {
    const PASS_ON: KeyAnswer = KeyAnswer {
        taken: false,
        next: NextWake::Unchanged,
    };
    const STOP: KeyAnswer = KeyAnswer {
        taken: true,
        next: NextWake::Unchanged,
    };
}

pub(crate) trait KeyboardEvents {
    /// A key message that the text services left. `base` is the key's own character
    /// (`keys::base_character`).
    fn key(
        &mut self,
        message: KeyMessage,
        mods: Modifiers,
        base: Option<char>,
        now_ns: i64,
    ) -> KeyAnswer;

    /// A key message that a text service took. The app does not hear of it, and the characters
    /// Windows makes of a press are dropped.
    fn eaten(&mut self, message: KeyMessage) -> KeyAnswer;

    /// A message that may carry a character. `None` leaves it to Windows: it is no character
    /// message, or the window takes no input.
    fn character(
        &mut self,
        msg: u32,
        wparam: usize,
        lparam: isize,
        mods: Modifiers,
        now_ns: i64,
    ) -> Option<KeyAnswer>;
}

impl<W: SurfaceWindow, A: AccessibilitySync> KeyboardEvents for Driver<W, WindowsInput, A> {
    fn key(
        &mut self,
        message: KeyMessage,
        mods: Modifiers,
        base: Option<char>,
        now_ns: i64,
    ) -> KeyAnswer {
        if !takes_input(self) {
            return KeyAnswer::PASS_ON;
        }
        let step = self.shell_input.keys.step(message, mods, base, false);
        let code = windows_key_code(message.scan_code, message.extended);
        let answer = to_app(self, step, |event| event.with_code(code), now_ns);
        if answer.taken && matches!(step, KeyStep::App(_)) {
            self.shell_input.keys.taken();
        }
        answer
    }

    fn eaten(&mut self, message: KeyMessage) -> KeyAnswer {
        self.shell_input
            .keys
            .step(message, Modifiers::default(), None, true);
        KeyAnswer::STOP
    }

    fn character(
        &mut self,
        msg: u32,
        wparam: usize,
        lparam: isize,
        mods: Modifiers,
        now_ns: i64,
    ) -> Option<KeyAnswer> {
        if !takes_input(self) {
            return None;
        }
        let step = self.shell_input.keys.character(msg, wparam, lparam, mods)?;
        let (scan_code, extended) = key_place(lparam);
        let code = windows_key_code(scan_code, extended);
        Some(to_app(self, step, |event| event.with_code(code), now_ns))
    }
}

/// Carries out `step`. `finish` completes the event before the app gets it.
fn to_app<W: SurfaceWindow, A: AccessibilitySync>(
    driver: &mut Driver<W, WindowsInput, A>,
    step: KeyStep,
    finish: impl FnOnce(KeyEvent) -> KeyEvent,
    now_ns: i64,
) -> KeyAnswer {
    match step {
        KeyStep::Stop => KeyAnswer::STOP,
        KeyStep::PassOn => KeyAnswer::PASS_ON,
        KeyStep::App(event) => {
            let taken = driver.core.key_or_back(finish(event));
            KeyAnswer {
                taken,
                next: driver.input(taken, now_ns),
            }
        }
    }
}
