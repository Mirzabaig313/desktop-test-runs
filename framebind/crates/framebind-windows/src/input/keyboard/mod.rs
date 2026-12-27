//! The key and character messages through the driver to the app, by the key route
//! (`keys::route`): the app first, and Windows (`DefWindowProcW`) for what it does not take, so
//! Alt+F4, Alt+Space and F10 keep their system meaning whenever the app leaves them.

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

/// What the window does with a key or character message, and what wakes the app next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "the window answers the message, or hands it to Windows"]
pub(crate) struct KeyAnswer {
    /// The message goes no further: the app took it, or the route stops it. Otherwise it goes to
    /// `DefWindowProcW`.
    pub(crate) taken: bool,
    pub(crate) next: NextWake,
}

impl KeyAnswer {
    /// To Windows, with nothing told to the app.
    const PASS_ON: KeyAnswer = KeyAnswer {
        taken: false,
        next: NextWake::Unchanged,
    };
    /// Stopped, with nothing told to the app.
    const STOP: KeyAnswer = KeyAnswer {
        taken: true,
        next: NextWake::Unchanged,
    };
}

/// The keyboard's messages, as the shell hands them to the driver.
pub(crate) trait KeyboardEvents {
    /// Takes one key message with `mods` held; `base` is the key's own character
    /// (`keys::base_character`). The text services were offered it and left it
    /// (`crate::tsf::keys`).
    fn key(
        &mut self,
        message: KeyMessage,
        mods: Modifiers,
        base: Option<char>,
        now_ns: i64,
    ) -> KeyAnswer;

    /// Takes one key message a text service ate: no app hears of it, and the characters
    /// Windows makes of a press are dropped.
    fn eaten(&mut self, message: KeyMessage) -> KeyAnswer;

    /// Takes one message that may carry a character, with `mods` held; `None` for one that is no
    /// character message and while the window takes no input: it goes to Windows.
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
        // The route stops a key a text service ate, and drops the characters of a press.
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

/// Carries out `step`: the app's key event, finished by `finish`, goes to `App::key_event`.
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
            let taken = driver.core.key_event(finish(event));
            KeyAnswer {
                taken,
                next: driver.input(taken, now_ns),
            }
        }
    }
}
