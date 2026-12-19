//! The driver's keyboard: the steps of the decoder (`wayland::keyboard`) as calls on the app's
//! core, the timer of a held key, and the dead key the field shows.
//!
//! A key that is held and a dead key that waits end on every way out: the key's own release or
//! the next key, the compositor's leave, a new keymap, the keyboard or the whole seat gone
//! ([`Driver::devices`]), the window suspended ([`Driver::configure`]) and its close
//! ([`Driver::finish`]). A dead key ends too when anything happens to the field it waits in: the
//! focus moves, the caret moves, or the app changes the text ([`Driver::after_app_call`]). What
//! the field shows of it stays as typed text then, as on Android; a press of the mouse or a
//! finger takes it out instead ([`AccentHold`]).
//!
//! A secret field shows nothing of a dead key, masked or revealed: the accent is held here until
//! the next key makes it a character, and is dropped when no such key comes.

use framebind_core::image::Zeroizing;
use framebind_core::{App, ElementId, ImeEdit, PlatformRequest};
use framebind_host::host::{AccentHold, HostCore, TypingField};
use framebind_host::surface::SurfaceWindow;
use framebind_host::vsync_arm::NextWake;

use super::Driver;
use crate::event_loop::TimerSetting;
use crate::wayland::keyboard::{
    ComposeKeys, KeyLayout, KeyStep, KeyboardSignal, KeyboardState, Typing,
};

/// What the driver keeps of the keyboard.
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

impl<W: SurfaceWindow> Driver<W> {
    /// Takes one event of the keyboard, received at `now_ns`. A leave also ends what the pointer
    /// and the touches have open, as a window that lost the focus does (`docs/host-contract.md`
    /// §5). The shell asks for [`Driver::repeat_timer`] after it.
    pub(crate) fn keyboard(&mut self, signal: KeyboardSignal, now_ns: i64) -> NextWake {
        if self.closed {
            return NextWake::Unchanged;
        }
        if matches!(signal, KeyboardSignal::Leave) {
            let wanted = self.end_input();
            self.keyboard.leave(&mut self.core, &mut None);
            return self.input(wanted, now_ns);
        }
        let typing = Typing {
            in_field: self.core.typing_field().is_some(),
            repeats: !self.suspended,
        };
        if signal.is_press() {
            self.keyboard.pressed_on = self.core.focused_element();
        }
        let mut wanted = None;
        self.keyboard
            .state
            .event(signal, typing, &mut carry_out(&mut self.core, &mut wanted));
        self.after_key(wanted, now_ns)
    }

    /// Takes the keyboard's new keymap. What was held or waits ends.
    pub(crate) fn key_layout(&mut self, layout: Box<dyn KeyLayout>, now_ns: i64) -> NextWake {
        if self.closed {
            return NextWake::Unchanged;
        }
        let mut wanted = None;
        self.keyboard
            .state
            .set_layout(layout, &mut carry_out(&mut self.core, &mut wanted));
        self.after_key(wanted, now_ns)
    }

    /// Takes the compose table of the user's locale.
    pub(crate) fn compose_keys(&mut self, compose: Box<dyn ComposeKeys>) {
        self.keyboard.state.set_compose(compose);
    }

    /// The held key's timer fired: the key once more, however late it is, unless the focus moved
    /// since its press (`KeyboardState::repeat`).
    pub(crate) fn key_repeated(&mut self, now_ns: i64) -> NextWake {
        if self.closed {
            return NextWake::Unchanged;
        }
        let mut wanted = None;
        let focus_moved = self.keyboard.pressed_on != self.core.focused_element();
        self.keyboard
            .state
            .repeat(focus_moved, &mut carry_out(&mut self.core, &mut wanted));
        self.after_key(wanted, now_ns)
    }

    /// What to do with the held key's timer; `None` when it stays as it is. The shell asks after
    /// every call into the driver.
    pub(crate) fn repeat_timer(&mut self) -> Option<TimerSetting> {
        self.keyboard.state.take_timer_change()
    }

    /// What wakes the app next after the steps of a key; `wanted` is `None` when there was none.
    fn after_key(&mut self, wanted: Option<bool>, now_ns: i64) -> NextWake {
        let waits = self.keyboard.state.is_waiting();
        self.keyboard.waits_in = if waits {
            self.core.typing_field()
        } else {
            None
        };
        match wanted {
            Some(wanted) => self.input(wanted, now_ns),
            None => NextWake::Unchanged,
        }
    }

    /// What follows every call into the app, a frame included: a dead key ends when something
    /// happened to its field, and the app's requests are taken. Returns whether a frame is wanted
    /// for it. No heap operation of its own.
    pub(super) fn after_app_call(&mut self) -> bool {
        let mut wanted = None;
        let keyboard = &mut self.keyboard;
        if keyboard.state.is_waiting() && keyboard.waits_in != self.core.typing_field() {
            let mut emit = carry_out(&mut self.core, &mut wanted);
            keyboard.state.end_waiting(&mut emit);
        }
        while let Some((request, _)) = self.core.next_request() {
            drop_request(request);
        }
        wanted.unwrap_or(false)
    }
}

/// Lets go of a request the host has no service for: the clipboard and the input method. A
/// request left in the queue would stay there, one for each key typed.
fn drop_request(request: PlatformRequest) {
    if let PlatformRequest::Copy { text, .. } = request {
        // It may be a revealed password.
        drop(Zeroizing::new(text));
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
