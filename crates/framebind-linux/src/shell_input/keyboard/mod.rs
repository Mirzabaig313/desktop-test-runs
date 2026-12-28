//! Turns the keyboard decoder's steps (`wayland::keyboard`) into calls on the app.
//!
//! A held key and a pending dead key end on every way out: the next key, the keyboard's leave, a
//! new keymap, a lost device, a suspended window and the close. A dead key also ends when its field
//! changes in any other way. Its accent then stays as typed text, but a mouse press or a touch
//! removes it ([`AccentHold`]).
//!
//! A secret field never shows a pending dead key. The accent is kept here until the next key
//! completes it, and is dropped if none does.

use framebind_core::{App, ElementId, ImeEdit};
use framebind_host::host::{AccentHold, HostCore, TypingField};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::LinuxInput;
use crate::event_loop::TimerSetting;
use crate::wayland::keyboard::{
    ComposeKeys, KeyLayout, KeyStep, KeyboardSignal, KeyboardState, Typing,
};
use framebind_host::driver::Driver;

#[derive(Default)]
pub(super) struct KeyboardInput {
    state: KeyboardState,
    /// The field a dead key waits in, as the last key left it. If the focused field differs,
    /// something else changed it.
    waits_in: Option<TypingField>,
    /// The focused element when the last key went down. The app may move the focus while it handles
    /// the key.
    pressed_on: Option<ElementId>,
}

impl KeyboardInput {
    /// The window lost the keyboard, or the seat did.
    pub(super) fn leave(&mut self, core: &mut HostCore, wanted: &mut Option<bool>) {
        self.state.leave(&mut carry_out(core, wanted));
    }

    /// Ends the held key and the dead key. The window keeps the keyboard.
    pub(super) fn end(&mut self, core: &mut HostCore, wanted: &mut Option<bool>) {
        self.state.end(&mut carry_out(core, wanted));
    }

    pub(super) fn is_repeating(&self) -> bool {
        self.state.is_repeating()
    }

    /// Ends a dead key whose field changed. Returns whether a frame is needed. Call it after every
    /// call into the app.
    pub(super) fn after_app_call(&mut self, core: &mut HostCore) -> bool {
        let mut wanted = None;
        if self.state.is_waiting() && self.waits_in != core.typing_field() {
            let mut emit = carry_out(core, &mut wanted);
            self.state.end_waiting(&mut emit);
        }
        wanted.unwrap_or(false)
    }
}

/// Lets `HostCore` end the dead key before a touch or a back gesture reaches the app.
impl AccentHold for KeyboardInput {
    fn drop_accent(&mut self, app: &mut App) -> bool {
        if !self.state.is_waiting() {
            return false;
        }
        let mut changed = false;
        if self.waits_in == TypingField::of(app) {
            self.state.take_back(&mut edit_app(app, &mut changed));
        } else {
            // The field has changed, so the accent is not there to remove.
            self.state.end_waiting(&mut |_| ());
        }
        changed
    }

    fn settle_accent(&mut self, app: &mut App) -> bool {
        let mut changed = false;
        self.state.end_waiting(&mut edit_app(app, &mut changed));
        changed
    }
}

/// The driver's entry points for keyboard events.
pub(crate) trait KeyboardEvents {
    /// Handles one event. A leave also ends open presses of the pointer and the touches. Call
    /// [`KeyboardEvents::repeat_timer`] after it.
    fn keyboard(&mut self, signal: KeyboardSignal, now_ns: i64) -> NextWake;

    /// Sets a new keymap and ends a held key and a dead key.
    fn key_layout(&mut self, layout: Box<dyn KeyLayout>, now_ns: i64) -> NextWake;

    /// Sets the compose table of the user's locale.
    fn compose_keys(&mut self, compose: Box<dyn ComposeKeys>);

    /// Repeats the held key once, however late the timer is, unless the focus moved since the
    /// press.
    fn key_repeated(&mut self, now_ns: i64) -> NextWake;

    /// The new setting of the held key's timer, if it changed. Call it after every call into the
    /// driver.
    fn repeat_timer(&mut self) -> Option<TimerSetting>;
}

impl<W: SurfaceWindow> KeyboardEvents for Driver<W, LinuxInput> {
    fn keyboard(&mut self, signal: KeyboardSignal, now_ns: i64) -> NextWake {
        if self.is_closed() {
            return NextWake::Unchanged;
        }
        if matches!(signal, KeyboardSignal::Leave) {
            let wanted = self.end_input();
            self.shell_input.keyboard.leave(&mut self.core, &mut None);
            return self.input(wanted, now_ns);
        }
        let typing = Typing {
            in_field: self.core.typing_field().is_some(),
            repeats: !self.is_suspended(),
        };
        if signal.is_press() {
            self.shell_input.keyboard.pressed_on = self.core.focused_element();
        }
        let mut wanted = None;
        let (input, core) = (&mut self.shell_input, &mut self.core);
        input.keyboard.state.event(signal, typing, &mut |step| {
            // Not called for a modifier alone, which has no step.
            if let Some(kept) = input.text_input.keep_preedit(core) {
                wanted = Some(wanted.unwrap_or(false) | kept);
            }
            carry_out(core, &mut wanted)(step);
        });
        after_key(self, wanted, now_ns)
    }

    fn key_layout(&mut self, layout: Box<dyn KeyLayout>, now_ns: i64) -> NextWake {
        if self.is_closed() {
            return NextWake::Unchanged;
        }
        let mut wanted = None;
        self.shell_input
            .keyboard
            .state
            .set_layout(layout, &mut carry_out(&mut self.core, &mut wanted));
        after_key(self, wanted, now_ns)
    }

    fn compose_keys(&mut self, compose: Box<dyn ComposeKeys>) {
        self.shell_input.keyboard.state.set_compose(compose);
    }

    fn key_repeated(&mut self, now_ns: i64) -> NextWake {
        if self.is_closed() {
            return NextWake::Unchanged;
        }
        let mut wanted = None;
        let focus_moved = self.shell_input.keyboard.pressed_on != self.core.focused_element();
        self.shell_input
            .keyboard
            .state
            .repeat(focus_moved, &mut carry_out(&mut self.core, &mut wanted));
        after_key(self, wanted, now_ns)
    }

    fn repeat_timer(&mut self) -> Option<TimerSetting> {
        self.shell_input.keyboard.state.take_timer_change()
    }
}

/// `wanted` is `None` if the key had no step.
fn after_key<W: SurfaceWindow>(
    driver: &mut Driver<W, LinuxInput>,
    wanted: Option<bool>,
    now_ns: i64,
) -> NextWake {
    let waits = driver.shell_input.keyboard.state.is_waiting();
    driver.shell_input.keyboard.waits_in = if waits {
        driver.core.typing_field()
    } else {
        None
    };
    match wanted {
        Some(wanted) => driver.input(wanted, now_ns),
        None => NextWake::Unchanged,
    }
}

/// Applies each step to `core`. `wanted` becomes `Some` with the first step, and true once one
/// needs a frame.
fn carry_out<'a>(
    core: &'a mut HostCore,
    wanted: &'a mut Option<bool>,
) -> impl FnMut(KeyStep<'_>) + use<'a> {
    move |step| {
        let wants = match step {
            KeyStep::Key(event) => core.key_or_back(event),
            _ => edit_of(step, core.typing_field()).is_some_and(|edit| core.ime_edit(edit)),
        };
        *wanted = Some(wanted.unwrap_or(false) | wants);
    }
}

/// Applies each step to `app` directly, for when `HostCore` is in the middle of a touch. Sets
/// `changed` once a step reached a field.
fn edit_app<'a>(app: &'a mut App, changed: &'a mut bool) -> impl FnMut(KeyStep<'_>) + use<'a> {
    move |step| {
        if let Some(edit) = edit_of(step, TypingField::of(app)) {
            *changed |= app.ime_edit(edit);
        }
    }
}

/// The edit that a step makes in `field`, if any. A secret field gets no composing text, so a dead
/// key does not show in it. `App::ime_edit` wipes the text for a secret field.
fn edit_of(step: KeyStep<'_>, field: Option<TypingField>) -> Option<ImeEdit> {
    let field = field?;
    match step {
        KeyStep::Key(_) => None,
        KeyStep::Show(text) => (!field.is_secret()).then(|| ImeEdit::Compose {
            text: text.to_owned(),
            cursor: 1,
        }),
        KeyStep::Type(text) => Some(ImeEdit::Commit {
            text: text.to_owned(),
            cursor: 1,
        }),
        KeyStep::Keep => field.is_composing().then_some(ImeEdit::FinishComposing),
    }
}

#[cfg(test)]
mod tests;
