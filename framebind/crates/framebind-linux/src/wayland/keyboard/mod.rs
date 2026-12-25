//! The keyboard of the seat (`wl_keyboard`): what each key becomes for the app, its repeat, the
//! dead keys and the Compose key.
//!
//! Plain numbers go in and [`KeyStep`]s come out. The layout and the compose table are
//! libxkbcommon's, behind [`KeyLayout`] and [`ComposeKeys`], so the decoder runs on any machine.
//!
//! Every number of the compositor is hostile input (guideline 38): a key, state or rate the
//! protocol does not allow is dropped, and a key counts only between an enter and its leave.
//!
//! A key, a character, a keysym and a modifier tell what is typed, which may be a password. So
//! nothing here is logged, no `Debug` prints one, and what is kept of it, the held key that
//! repeats and the text that waits, is wiped when it ends.

use std::fmt;

use framebind_core::image::Zeroizing;
use framebind_core::{Key, KeyEvent, Modifiers};

use crate::event_loop::TimerSetting;
use keys::{event_of, moves_the_focus, waiting_character};
use pending::Waiting;
use repeat::Repeat;

#[cfg(test)]
pub(crate) mod fake;
pub(crate) mod keys;
mod pending;
mod repeat;

/// `wl_keyboard.key_state`.
const KEY_RELEASED: u32 = 0;
const KEY_PRESSED: u32 = 1;

/// The longest text one sequence makes, in UTF-8 bytes; a longer one types nothing. The longest
/// libxkbcommon takes is 255 bytes (`XKB_COMPOSE_MAX_STRING_SIZE`).
pub(crate) const MAX_COMPOSED_BYTES: usize = 255;

/// One event of `wl_keyboard`, as plain numbers; the keymap comes as a [`KeyLayout`].
///
/// Its `Debug` prints the kind of event only.
#[derive(Clone, Copy)]
pub(crate) enum KeyboardSignal {
    /// The window has the keyboard. The keys down then are not handed on: the protocol forbids
    /// taking them for presses.
    Enter,
    Leave,
    /// `code` is an evdev code, `state` a `wl_keyboard.key_state`.
    Key {
        code: u32,
        state: u32,
    },
    Modifiers(ModifierMasks),
    RepeatInfo {
        /// Repeats a second.
        rate: i32,
        delay_ms: i32,
    },
}

impl KeyboardSignal {
    /// Whether it is a key going down. A release, which may be of another key than the one held,
    /// is not.
    pub(crate) fn is_press(&self) -> bool {
        matches!(
            self,
            KeyboardSignal::Key {
                state: KEY_PRESSED,
                ..
            }
        )
    }
}

impl fmt::Debug for KeyboardSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            KeyboardSignal::Enter => "Enter",
            KeyboardSignal::Leave => "Leave",
            KeyboardSignal::Key { .. } => "Key(_)",
            KeyboardSignal::Modifiers(_) => "Modifiers(_)",
            KeyboardSignal::RepeatInfo { .. } => "RepeatInfo(_)",
        })
    }
}

/// The modifiers and the layout in effect, as `wl_keyboard.modifiers` sends them: numbers only
/// the keymap gives a meaning.
///
/// No `Debug`: a held Shift tells something of what is typed.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ModifierMasks {
    pub(crate) depressed: u32,
    pub(crate) latched: u32,
    pub(crate) locked: u32,
    /// The layout, of those the keymap has.
    pub(crate) group: u32,
}

/// The keyboard's layout: the compositor's keymap with the modifiers in effect.
pub(crate) trait KeyLayout {
    /// Puts `masks` in effect; any number is accepted.
    fn set_modifiers(&mut self, masks: ModifierMasks);
    /// The modifiers in effect.
    fn modifiers(&self) -> Modifiers;
    /// The key with the evdev code `code`, which may be any number, as it is with the modifiers
    /// in effect. `None` for one the keymap has no keysym for.
    fn key(&self, code: u32) -> Option<PressedKey>;
}

/// A key, as the layout has it now. No `Debug`: it tells what is typed.
#[derive(Clone, Copy)]
pub(crate) struct PressedKey {
    /// Its keysym.
    pub(crate) symbol: u32,
    /// The character of the keysym, if it has one; a control character for Enter and its like.
    pub(crate) character: Option<char>,
    /// The character the key has with no modifier in effect, on the same layout.
    pub(crate) base: Option<char>,
    /// Whether the keymap lets it repeat.
    pub(crate) repeats: bool,
    /// Whether the layout in effect is Latin (`keys::holds_latin_letters`), decided once for each
    /// keymap and layout, which decides how a shortcut names the key.
    pub(crate) latin: bool,
    /// Whether Shift chose the keysym: the key has another with Shift let go.
    pub(crate) shift_used: bool,
}

/// The user's compose table, with its place in the sequence being typed.
pub(crate) trait ComposeKeys {
    /// Takes the next keysym.
    fn feed(&mut self, symbol: u32) -> Fed;
    /// Writes the UTF-8 text of the sequence [`Fed::Composed`] told of, as much as fits, and
    /// returns its whole length.
    fn text(&self, into: &mut [u8]) -> usize;
    /// Forgets the sequence.
    fn reset(&mut self);
}

/// What a keysym did to the sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fed {
    /// A modifier key, which has no part in a sequence.
    Ignored,
    /// No sequence starts with it, and none waited.
    Nothing,
    /// It starts a sequence or goes on with one.
    Waiting,
    /// It ends the sequence, whose text is ready.
    Composed,
    /// The sequence that waited does not go on with it, and is over.
    Cancelled,
}

/// `enum xkb_compose_feed_result` of `xkbcommon/xkbcommon-compose.h`.
pub(crate) const COMPOSE_FEED_IGNORED: u32 = 0;
pub(crate) const COMPOSE_FEED_ACCEPTED: u32 = 1;

/// `enum xkb_compose_status` of the same header.
pub(crate) const COMPOSE_NOTHING: u32 = 0;
pub(crate) const COMPOSE_COMPOSING: u32 = 1;
pub(crate) const COMPOSE_COMPOSED: u32 = 2;
pub(crate) const COMPOSE_CANCELLED: u32 = 3;

impl Fed {
    /// What the library's two answers to a keysym say, read as plain numbers: the result of
    /// `xkb_compose_state_feed` and the status after it. A number the header does not have is
    /// taken as the safe answer: an unknown result as ignored, an unknown status as cancelled,
    /// so nothing waits on it.
    pub(crate) fn of(result: u32, status: u32) -> Fed {
        if result != COMPOSE_FEED_ACCEPTED {
            return Fed::Ignored;
        }
        match status {
            COMPOSE_NOTHING => Fed::Nothing,
            COMPOSE_COMPOSING => Fed::Waiting,
            COMPOSE_COMPOSED => Fed::Composed,
            _ => Fed::Cancelled,
        }
    }
}

/// One call into the app's core, in the order the decoder makes them. The text is wiped once the
/// call returns.
///
/// Its `Debug` prints the kind of step only.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum KeyStep<'a> {
    /// `HostCore::key_event`.
    Key(KeyEvent),
    /// The text that waits is now this: shown as composing text, except in a secret field, which
    /// shows nothing of it.
    Show(&'a str),
    /// This text is typed, in place of what [`KeyStep::Show`] shows.
    Type(&'a str),
    /// What [`KeyStep::Show`] shows stays as typed text.
    Keep,
}

impl fmt::Debug for KeyStep<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            KeyStep::Key(_) => "Key(_)",
            KeyStep::Show(_) => "Show(_)",
            KeyStep::Type(_) => "Type(_)",
            KeyStep::Keep => "Keep",
        })
    }
}

/// What the decoder knows of the window when a key comes.
#[derive(Clone, Copy)]
pub(crate) struct Typing {
    /// A field takes typed text, so dead keys and the Compose key work.
    pub(crate) in_field: bool,
    /// A held key may repeat: the window is shown.
    pub(crate) repeats: bool,
}

/// The keyboard, as far as this window knows it. No `Debug`.
#[derive(Default)]
pub(crate) struct KeyboardState {
    /// `None` before the first keymap: keys do nothing.
    layout: Option<Box<dyn KeyLayout>>,
    /// `None` where the user's locale has no table: dead keys type nothing.
    compose: Option<Box<dyn ComposeKeys>>,
    masks: ModifierMasks,
    /// The window has the keyboard. Keys that come while it has not are dropped.
    focused: bool,
    repeat: Repeat,
    waiting: Waiting,
}

impl KeyboardState {
    /// Takes the compositor's new keymap. What is held or waits belongs to the old one and ends.
    pub(crate) fn set_layout(
        &mut self,
        mut layout: Box<dyn KeyLayout>,
        emit: &mut impl FnMut(KeyStep<'_>),
    ) {
        self.end(emit);
        layout.set_modifiers(self.masks);
        self.layout = Some(layout);
    }

    /// Takes the user's compose table.
    pub(crate) fn set_compose(&mut self, compose: Box<dyn ComposeKeys>) {
        self.compose = Some(compose);
    }

    /// Takes one event and makes its steps. No heap operation.
    pub(crate) fn event(
        &mut self,
        signal: KeyboardSignal,
        typing: Typing,
        emit: &mut impl FnMut(KeyStep<'_>),
    ) {
        match signal {
            KeyboardSignal::Enter => {
                // For a leave that was lost.
                self.end(emit);
                self.focused = true;
            }
            KeyboardSignal::Leave => self.leave(emit),
            KeyboardSignal::Modifiers(masks) => self.set_masks(masks),
            KeyboardSignal::RepeatInfo { rate, delay_ms } => self.repeat.set_pace(rate, delay_ms),
            KeyboardSignal::Key { .. } if !self.focused => {}
            KeyboardSignal::Key { code, state } => match state {
                KEY_PRESSED => self.press(code, typing, emit),
                KEY_RELEASED => self.repeat.release(code),
                // `repeated` comes only from version 10 of the seat on.
                _ => {}
            },
        }
    }

    /// The window has the keyboard no longer, or the keyboard is gone: no key is down, no
    /// modifier is in effect and nothing waits.
    pub(crate) fn leave(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        self.end(emit);
        self.focused = false;
        self.set_masks(ModifierMasks::default());
    }

    /// Ends what is open: the repeat of a held key, whose release then goes nowhere, and what
    /// waits for its next key. The window keeps the keyboard.
    pub(crate) fn end(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        self.repeat.stop();
        self.end_waiting(emit);
    }

    /// Ends what waits for its next key. What the field shows of it stays as typed text.
    pub(crate) fn end_waiting(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        if self.waiting.is_open() {
            self.forget_waiting();
            emit(KeyStep::Keep);
        }
    }

    /// Whether a dead key or a Compose key's sequence waits for its next key.
    pub(crate) fn is_waiting(&self) -> bool {
        self.waiting.is_open()
    }

    /// The repeat's timer fired: the held key again, as it is with the modifiers now in effect.
    /// `focus_moved` says that the focus is on another element than at the press: then only a
    /// key that moves the focus itself goes on (`keys::moves_the_focus`), and any other ends, so
    /// a letter held in one field does not type into the next.
    pub(crate) fn repeat(&mut self, focus_moved: bool, emit: &mut impl FnMut(KeyStep<'_>)) {
        let Some(code) = self.repeat.fired() else {
            return;
        };
        match self.read(code) {
            Some((_, _, Some(event))) if !focus_moved || moves_the_focus(event.key) => {
                emit(KeyStep::Key(event.with_repeat(true)));
            }
            _ => self.repeat.stop(),
        }
    }

    /// Whether a held key repeats, so its timer runs.
    pub(crate) fn is_repeating(&self) -> bool {
        self.repeat.is_running()
    }

    /// What to do with the repeat's timer, once for each change.
    pub(crate) fn take_timer_change(&mut self) -> Option<TimerSetting> {
        self.repeat.take_change()
    }

    fn set_masks(&mut self, masks: ModifierMasks) {
        self.masks = masks;
        if let Some(layout) = &mut self.layout {
            layout.set_modifiers(masks);
        }
    }

    /// The key `code` with the modifiers in effect, and its event, if it has one for the app.
    fn read(&self, code: u32) -> Option<(PressedKey, Modifiers, Option<KeyEvent>)> {
        let layout = self.layout.as_ref()?;
        let pressed = layout.key(code)?;
        let mods = layout.modifiers();
        Some((pressed, mods, event_of(&pressed, code, mods)))
    }

    /// A key went down. Any other key's repeat ends, also for a key that types nothing.
    fn press(&mut self, code: u32, typing: Typing, emit: &mut impl FnMut(KeyStep<'_>)) {
        self.repeat.stop();
        let Some((pressed, mods, event)) = self.read(code) else {
            return;
        };
        if typing.in_field && self.compose(&pressed, mods, event, emit) {
            return;
        }
        let Some(event) = event else {
            return;
        };
        emit(KeyStep::Key(event));
        if pressed.repeats && typing.repeats {
            self.repeat.start(code);
        }
    }

    /// Hands a key to the compose table. True when the press is done: it is part of a sequence,
    /// or took the one that waits back.
    ///
    /// A key that does not go on with what waits leaves it as typed text and is then a key of its
    /// own, which may start the next sequence; so ´ and then x types both, as on Android.
    /// Backspace takes what waits back. A shortcut is never part of a sequence.
    fn compose(
        &mut self,
        pressed: &PressedKey,
        mods: Modifiers,
        event: Option<KeyEvent>,
        emit: &mut impl FnMut(KeyStep<'_>),
    ) -> bool {
        if self.compose.is_none() {
            return false;
        }
        if mods.ctrl || mods.alt || mods.meta {
            // A modifier key with another one held has no event, and changes nothing yet.
            if event.is_some() {
                self.type_waiting(emit);
            }
            return false;
        }
        let takes_back = event.is_some_and(|event| event.key == Key::Backspace) && !mods.shift;
        if takes_back && self.waiting.is_open() {
            self.take_back(emit);
            return true;
        }
        match self.feed(pressed, emit) {
            Fed::Waiting | Fed::Composed => true,
            Fed::Ignored | Fed::Nothing => false,
            Fed::Cancelled => {
                self.type_waiting(emit);
                matches!(self.feed(pressed, emit), Fed::Waiting | Fed::Composed)
            }
        }
    }

    /// Feeds the table one key and shows or types what it makes.
    fn feed(&mut self, pressed: &PressedKey, emit: &mut impl FnMut(KeyStep<'_>)) -> Fed {
        let Some(compose) = &mut self.compose else {
            return Fed::Nothing;
        };
        let fed = compose.feed(pressed.symbol);
        match fed {
            Fed::Waiting => {
                if !self.waiting.push(waiting_character(pressed)) {
                    return Fed::Cancelled;
                }
                if !self.waiting.text().is_empty() {
                    emit(KeyStep::Show(self.waiting.text()));
                }
            }
            Fed::Composed => {
                let mut bytes = Zeroizing::new([0; MAX_COMPOSED_BYTES + 1]);
                let len = compose.text(&mut *bytes);
                match composed_text(&*bytes, len) {
                    Some(text) => {
                        self.forget_waiting();
                        emit(KeyStep::Type(text));
                    }
                    None => self.take_back(emit),
                }
            }
            Fed::Ignored | Fed::Nothing | Fed::Cancelled => {}
        }
        fed
    }

    /// What waits becomes typed text.
    fn type_waiting(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        if !self.waiting.text().is_empty() {
            emit(KeyStep::Type(self.waiting.text()));
        }
        self.forget_waiting();
    }

    /// What waits goes, and the field shows nothing of it.
    pub(crate) fn take_back(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        if !self.waiting.text().is_empty() {
            emit(KeyStep::Show(""));
        }
        self.forget_waiting();
    }

    /// Wipes what waits, here and in the compose table.
    fn forget_waiting(&mut self) {
        self.waiting.clear();
        if let Some(compose) = &mut self.compose {
            compose.reset();
        }
    }
}

/// The text of a finished sequence: the first `len` of `bytes`, or `None` when it is longer than
/// they hold, is not UTF-8, or has a control character, which types nothing as it does from a
/// key. The user writes these texts (`~/.XCompose`).
fn composed_text(bytes: &[u8], len: usize) -> Option<&str> {
    let bytes = bytes.get(..len).filter(|_| len <= MAX_COMPOSED_BYTES)?;
    std::str::from_utf8(bytes)
        .ok()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

#[cfg(test)]
mod tests;
