//! Decodes `wl_keyboard`: keys, their repeat, dead keys and the Compose key.
//!
//! `libxkbcommon` is behind [`KeyLayout`] and [`ComposeKeys`], so the decoder is tested without it.
//! Values the protocol does not allow are dropped, and keys count only between an enter and its
//! leave.
//!
//! Keys may be parts of a password. Nothing here is logged, no `Debug` prints them, and the held
//! key and the waiting text are wiped when they end.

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

/// Values of `wl_keyboard.key_state`.
const KEY_RELEASED: u32 = 0;
const KEY_PRESSED: u32 = 1;

/// In UTF-8 bytes. libxkbcommon's own limit (`XKB_COMPOSE_MAX_STRING_SIZE`), its NUL not counted.
pub(crate) const MAX_COMPOSED_BYTES: usize = 255;

/// A `wl_keyboard` event. `Debug` prints only its kind. The keymap comes as a [`KeyLayout`].
#[derive(Clone, Copy)]
pub(crate) enum KeyboardSignal {
    /// Keys that are down at the enter are left out: the protocol forbids treating them as presses.
    Enter,
    Leave,
    /// `code` is an evdev code, `state` a `wl_keyboard.key_state`.
    Key {
        code: u32,
        state: u32,
    },
    Modifiers(ModifierMasks),
    RepeatInfo {
        /// Repeats per second.
        rate: i32,
        delay_ms: i32,
    },
}

impl KeyboardSignal {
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

/// The arguments of `wl_keyboard.modifiers`. Only the keymap gives them a meaning.
///
/// No `Debug`, because a held Shift tells something about what is typed.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ModifierMasks {
    pub(crate) depressed: u32,
    pub(crate) latched: u32,
    pub(crate) locked: u32,
    /// The index of the active layout.
    pub(crate) group: u32,
}

/// The compositor's keymap and its modifiers.
pub(crate) trait KeyLayout {
    /// Accepts any number.
    fn set_modifiers(&mut self, masks: ModifierMasks);
    fn modifiers(&self) -> Modifiers;
    /// The key for any evdev `code` under the current modifiers. `None` if it has no keysym.
    fn key(&self, code: u32) -> Option<PressedKey>;
}

/// What a key means at the moment. No `Debug`, because it tells what is typed.
#[derive(Clone, Copy)]
pub(crate) struct PressedKey {
    /// The keysym.
    pub(crate) symbol: u32,
    /// The keysym's character. A control character for Enter and similar keys.
    pub(crate) character: Option<char>,
    /// The key's character without modifiers.
    pub(crate) base: Option<char>,
    /// Whether the keymap lets the key repeat.
    pub(crate) repeats: bool,
    /// Whether the active layout is Latin (`keys::holds_latin_letters`).
    pub(crate) latin: bool,
    /// Whether the key has another keysym without Shift.
    pub(crate) shift_used: bool,
}

/// The user's compose table and the current sequence.
pub(crate) trait ComposeKeys {
    fn feed(&mut self, symbol: u32) -> Fed;
    /// Writes as much of the composed text as fits, and returns its full length in bytes.
    fn text(&self, into: &mut [u8]) -> usize;
    /// Forgets the sequence.
    fn reset(&mut self);
}

/// What a keysym did to the sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fed {
    /// A modifier key, which does not affect a sequence.
    Ignored,
    /// It starts no sequence, and none was open.
    Nothing,
    /// The sequence needs more keys.
    Waiting,
    /// The sequence is complete and its text is ready.
    Composed,
    /// The key does not continue the open sequence, which is over.
    Cancelled,
}

/// `enum xkb_compose_feed_result` in `xkbcommon/xkbcommon-compose.h`.
pub(crate) const COMPOSE_FEED_IGNORED: u32 = 0;
pub(crate) const COMPOSE_FEED_ACCEPTED: u32 = 1;

/// `enum xkb_compose_status` in the same header.
pub(crate) const COMPOSE_NOTHING: u32 = 0;
pub(crate) const COMPOSE_COMPOSING: u32 = 1;
pub(crate) const COMPOSE_COMPOSED: u32 = 2;
pub(crate) const COMPOSE_CANCELLED: u32 = 3;

impl Fed {
    /// Combines the result of `xkb_compose_state_feed` with the status after it. An unknown result
    /// counts as ignored and an unknown status as cancelled, so nothing waits on it.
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

/// One call on the app. `Debug` prints only its kind.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum KeyStep<'a> {
    /// `HostCore::key_event`.
    Key(KeyEvent),
    /// Shows this as the waiting text. A secret field shows nothing.
    Show(&'a str),
    /// Types this in place of the waiting text.
    Type(&'a str),
    /// Keeps the waiting text as typed text.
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

/// The state of the window when a key arrives.
#[derive(Clone, Copy)]
pub(crate) struct Typing {
    /// A field has the focus, so dead keys and Compose work.
    pub(crate) in_field: bool,
    /// False for a window that is not shown.
    pub(crate) repeats: bool,
}

/// The keyboard's state. No `Debug`, because it tells what is typed.
#[derive(Default)]
pub(crate) struct KeyboardState {
    /// `None` before the first keymap. Keys then do nothing.
    layout: Option<Box<dyn KeyLayout>>,
    /// `None` if the user's locale has no table. Dead keys then type nothing.
    compose: Option<Box<dyn ComposeKeys>>,
    masks: ModifierMasks,
    /// Whether the window has the keyboard. Keys are dropped while it does not.
    focused: bool,
    repeat: Repeat,
    waiting: Waiting,
}

impl KeyboardState {
    /// Sets a new keymap. Ends a held key and a waiting sequence.
    pub(crate) fn set_layout(
        &mut self,
        mut layout: Box<dyn KeyLayout>,
        emit: &mut impl FnMut(KeyStep<'_>),
    ) {
        self.end(emit);
        layout.set_modifiers(self.masks);
        self.layout = Some(layout);
    }

    pub(crate) fn set_compose(&mut self, compose: Box<dyn ComposeKeys>) {
        self.compose = Some(compose);
    }

    /// Handles one event.
    pub(crate) fn event(
        &mut self,
        signal: KeyboardSignal,
        typing: Typing,
        emit: &mut impl FnMut(KeyStep<'_>),
    ) {
        match signal {
            KeyboardSignal::Enter => {
                // In case the leave was lost.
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
                // `repeated` is only sent from version 10 of the seat on.
                _ => {}
            },
        }
    }

    /// The window lost the keyboard, or the keyboard is gone. Clears the modifiers too.
    pub(crate) fn leave(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        self.end(emit);
        self.focused = false;
        self.set_masks(ModifierMasks::default());
    }

    /// Ends the repeat of a held key and a waiting sequence. The window keeps the keyboard.
    pub(crate) fn end(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        self.repeat.stop();
        self.end_waiting(emit);
    }

    /// Ends a waiting sequence and keeps what the field shows as typed text.
    pub(crate) fn end_waiting(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        if self.waiting.is_open() {
            self.forget_waiting();
            emit(KeyStep::Keep);
        }
    }

    /// Whether a dead key or a Compose sequence waits for its next key.
    pub(crate) fn is_waiting(&self) -> bool {
        self.waiting.is_open()
    }

    /// Repeats the held key under the current modifiers. After a focus change only keys that move
    /// the focus go on, so a letter held in one field is not typed into the next.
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

    pub(crate) fn is_repeating(&self) -> bool {
        self.repeat.is_running()
    }

    /// The new setting of the repeat timer, if it changed.
    pub(crate) fn take_timer_change(&mut self) -> Option<TimerSetting> {
        self.repeat.take_change()
    }

    fn set_masks(&mut self, masks: ModifierMasks) {
        self.masks = masks;
        if let Some(layout) = &mut self.layout {
            layout.set_modifiers(masks);
        }
    }

    /// The key, the modifiers and the app's event for it, if there is one.
    fn read(&self, code: u32) -> Option<(PressedKey, Modifiers, Option<KeyEvent>)> {
        let layout = self.layout.as_ref()?;
        let pressed = layout.key(code)?;
        let mods = layout.modifiers();
        Some((pressed, mods, event_of(&pressed, code, mods)))
    }

    /// Any press ends the repeat of another key, even one that types nothing.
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

    /// Passes a key to the compose table. True if the key is used up.
    ///
    /// A key that does not continue the sequence leaves the waiting text as typed and then counts
    /// by itself, so ´ and x types both. Backspace removes the waiting text. Shortcuts are never
    /// part of a sequence.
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
            // A modifier key pressed with another held has no event and changes nothing yet.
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

    /// Feeds the table one key, and shows or types the result.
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

    /// Types the waiting text.
    fn type_waiting(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        if !self.waiting.text().is_empty() {
            emit(KeyStep::Type(self.waiting.text()));
        }
        self.forget_waiting();
    }

    /// Removes the waiting text from the field.
    pub(crate) fn take_back(&mut self, emit: &mut impl FnMut(KeyStep<'_>)) {
        if !self.waiting.text().is_empty() {
            emit(KeyStep::Show(""));
        }
        self.forget_waiting();
    }

    /// Wipes the waiting text, here and in the compose table.
    fn forget_waiting(&mut self) {
        self.waiting.clear();
        if let Some(compose) = &mut self.compose {
            compose.reset();
        }
    }
}

/// The text of a finished sequence. `None` if it is too long, not UTF-8 or has a control character.
/// The user can write these texts in `~/.XCompose`.
fn composed_text(bytes: &[u8], len: usize) -> Option<&str> {
    let bytes = bytes.get(..len).filter(|_| len <= MAX_COMPOSED_BYTES)?;
    std::str::from_utf8(bytes)
        .ok()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

#[cfg(test)]
mod tests;
