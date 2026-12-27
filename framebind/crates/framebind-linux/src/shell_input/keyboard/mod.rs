//! The shell's keyboard input: the steps of the decoder (`wayland::keyboard`) as calls on the app's
//! core, the timer of a held key, and the dead key the field shows.
//!
//! A key that is held and a dead key that waits end on every way out: the key's own release or
//! the next key, the compositor's leave, a new keymap, the keyboard or the whole seat gone
//! ([`SeatEvents::devices`]), the window suspended ([`Driver::configure`]) and its close
//! ([`Driver::finish`]). A dead key ends too when anything happens to the field it waits in: the
//! focus moves, the caret moves, or the app changes the text ([`ShellInput::after_app_call`]).
//! What the field shows of it stays as typed text then, as on Android; a press of the mouse or a
//! finger takes it out instead ([`AccentHold`]).
//!
//! [`SeatEvents::devices`]: super::seat::SeatEvents::devices
//! [`ShellInput::after_app_call`]: framebind_host::driver::ShellInput::after_app_call
//!
//! A secret field shows nothing of a dead key, masked or revealed: the accent is held here until
//! the next key makes it a character, and is dropped when no such key comes.

use framebind_core::{App, ElementId, ImeEdit};
use framebind_host::host::{AccentHold, AccessibilitySync, HostCore, TypingField};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::LinuxInput;
use crate::event_loop::TimerSetting;
use crate::wayland::keyboard::{
    ComposeKeys, KeyLayout, KeyStep, KeyboardSignal, KeyboardState, Typing,
};
use framebind_host::driver::Driver;

/// What the shell keeps of the keyboard.
#[derive(Default)]
pub(super) struct KeyboardInput {
    state: KeyboardState,
    /// The field a dead key waits in, as the last key left it. Another one means that something
    /// else happened to it since.
    waits_in: Option<TypingField>,
    /// The element that had the focus when the last key went down, before the app took the key,
    /// which may move the focus (Enter on a button that focuses a field).
    pressed_on: Option<ElementId>,
}

impl KeyboardInput {
    /// The window lost the keyboard, or the keyboard is gone.
    pub(super) fn leave(&mut self, core: &mut HostCore, wanted: &mut Option<bool>) {
        self.state.leave(&mut carry_out(core, wanted));
    }

    /// Ends the held key and the dead key; the window keeps the keyboard.
    pub(super) fn end(&mut self, core: &mut HostCore, wanted: &mut Option<bool>) {
        self.state.end(&mut carry_out(core, wanted));
    }

    /// Whether a held key repeats, so its timer runs.
    pub(super) fn is_repeating(&self) -> bool {
        self.state.is_repeating()
    }

    /// What follows every call into the app, a frame included: a dead key ends when something
    /// happened to its field. Returns whether a frame is wanted for it. No heap operation of its
    /// own.
    pub(super) fn after_app_call(&mut self, core: &mut HostCore) -> bool {
        let mut wanted = None;
        if self.state.is_waiting() && self.waits_in != core.typing_field() {
            let mut emit = carry_out(core, &mut wanted);
            self.state.end_waiting(&mut emit);
        }
        wanted.unwrap_or(false)
    }
}

/// The dead key for the touches and the back of `HostCore`, which end it before they reach the
/// app.
impl AccentHold for KeyboardInput {
    fn drop_accent(&mut self, app: &mut App) -> bool {
        if !self.state.is_waiting() {
            return false;
        }
        let mut changed = false;
        if self.waits_in == TypingField::of(app) {
            self.state.take_back(&mut edit_app(app, &mut changed));
        } else {
            // It left the field already: what is there is not the accent's to take.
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

/// The keyboard's events, as the shell hands them to the driver.
pub(crate) trait KeyboardEvents {
    /// Takes one event of the keyboard, received at `now_ns`. A leave also ends what the pointer
    /// and the touches have open, as a window that lost the focus does (`docs/host-contract.md`
    /// §5). The shell asks for [`KeyboardEvents::repeat_timer`] after it.
    fn keyboard(&mut self, signal: KeyboardSignal, now_ns: i64) -> NextWake;

    /// Takes the keyboard's new keymap. What was held or waits ends.
    fn key_layout(&mut self, layout: Box<dyn KeyLayout>, now_ns: i64) -> NextWake;

    /// Takes the compose table of the user's locale.
    fn compose_keys(&mut self, compose: Box<dyn ComposeKeys>);

    /// The held key's timer fired: the key once more, however late it is, unless the focus moved
    /// since its press (`KeyboardState::repeat`).
    fn key_repeated(&mut self, now_ns: i64) -> NextWake;

    /// What to do with the held key's timer; `None` when it stays as it is. The shell asks after
    /// every call into the driver.
    fn repeat_timer(&mut self) -> Option<TimerSetting>;
}

impl<W: SurfaceWindow, A: AccessibilitySync> KeyboardEvents for Driver<W, LinuxInput, A> {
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
            // A step that acts keeps the input method's preedit first; a modifier makes none.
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

/// What wakes the app next after the steps of a key; `wanted` is `None` when there was none.
fn after_key<W: SurfaceWindow, A: AccessibilitySync>(
    driver: &mut Driver<W, LinuxInput, A>,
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

/// Makes each step's call on `core`. `wanted` is `Some` once a step came, and true when one of
/// them wants a frame.
fn carry_out<'a>(
    core: &'a mut HostCore,
    wanted: &'a mut Option<bool>,
) -> impl FnMut(KeyStep<'_>) + use<'a> {
    move |step| {
        let wants = match step {
            KeyStep::Key(event) => core.key_event(event),
            _ => edit_of(step, core.typing_field()).is_some_and(|edit| core.ime_edit(edit)),
        };
        *wanted = Some(wanted.unwrap_or(false) | wants);
    }
}

/// Makes the edits of the steps on `app` itself, where `HostCore` is in the middle of a touch.
/// `changed` is true once one of them reached a field.
fn edit_app<'a>(app: &'a mut App, changed: &'a mut bool) -> impl FnMut(KeyStep<'_>) + use<'a> {
    move |step| {
        if let Some(edit) = edit_of(step, TypingField::of(app)) {
            *changed |= app.ime_edit(edit);
        }
    }
}

/// The edit a step makes of `field`; `None` for a key and for one that changes nothing. A secret
/// field gets no composing text, so what waits never shows in it.
///
/// The field wipes the text of the edit when it is a secret (`App::ime_edit`).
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
