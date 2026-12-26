//! Who gets a key (desktop spec §8.1, item 5): the text service first, then the app, then
//! Windows. The characters Windows makes of a key the app took are dropped, so Backspace and
//! Enter never act twice.

use framebind_core::{Key, KeyEvent, Modifiers};

use super::{VK_PACKET, character_event, key_of, system_character_event};
use crate::messages::character::{
    CharacterStep, Characters, WM_CHAR, WM_DEADCHAR, WM_SYSCHAR, WM_SYSDEADCHAR,
};
use crate::messages::key::KeyMessage;

/// What the shell does with a key or character message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyStep {
    /// It goes no further: the text service took it, or it is a character of a key already
    /// handled.
    Stop,
    /// The app gets it first. When `App::key_event` answers true the message goes no further,
    /// and for a key message the shell calls [`KeyRoute::taken`]; otherwise it is passed on.
    App(KeyEvent),
    /// Not the app's: to `DefWindowProcW`.
    PassOn,
}

/// Whether the characters of the last key are dropped, and the characters' kept half. A dropped
/// character drops the kept half with it.
#[derive(Debug)]
pub(crate) struct KeyRoute {
    drops: bool,
    /// The last key pressed was `VK_PACKET`: its character is text a program sent.
    sent: bool,
    characters: Characters,
}

impl KeyRoute {
    pub(crate) fn new() -> KeyRoute {
        KeyRoute {
            drops: false,
            sent: false,
            characters: Characters::new(),
        }
    }

    /// The step of `message` with `mods` held. `base` is the key's own character
    /// ([`super::base_character`] of what the keyboard layout answers), and `eaten` says whether
    /// the text service took the key (`ITfKeystrokeMgr::KeyDown` or `KeyUp`; false where no text
    /// service is asked, as in a secret field).
    ///
    /// Every key message decides the characters after it afresh: those of a key the text
    /// service or the app took are dropped, and a release ends the drop, since a character with
    /// no key of its own may follow. A key that goes to the app as its character (Ctrl+Space)
    /// drops them too, taken or not: the app hears of one press once.
    pub(crate) fn step(
        &mut self,
        message: KeyMessage,
        mods: Modifiers,
        base: Option<char>,
        eaten: bool,
    ) -> KeyStep {
        self.drops = eaten && !message.released;
        if !message.released {
            self.sent = message.virtual_key == VK_PACKET;
        }
        if eaten {
            return KeyStep::Stop;
        }
        if message.released {
            return KeyStep::PassOn;
        }
        if self.sent {
            // No key: Windows makes its character next.
            return KeyStep::PassOn;
        }
        match key_of(message.virtual_key, mods, base) {
            Some(key) => {
                self.drops = matches!(key, Key::Char(_));
                KeyStep::App(KeyEvent::new(key, mods).with_repeat(message.repeat))
            }
            None => KeyStep::PassOn,
        }
    }

    /// The app took the key of the last step.
    pub(crate) fn taken(&mut self) {
        self.drops = true;
    }

    /// The step of a character message with `mods` held. `None` for another message, and for a
    /// dead key's, whose character comes later: both go to `DefWindowProcW`.
    ///
    /// A character typed with Alt goes to the app first, a field's focus or not: the Windows
    /// driver's field keys make it a shortcut there and no text (`crate::input::FIELD_KEYS`), so
    /// when no shortcut takes it, `App::key_event` answers false and it goes to Windows, where
    /// Alt+Space opens the window menu.
    ///
    /// A character a program sent is text with no modifier. The user may still hold the keys that
    /// started a password manager, and Ctrl with an `a` or a `v` would select or paste.
    pub(crate) fn character(
        &mut self,
        msg: u32,
        wparam: usize,
        lparam: isize,
        mods: Modifiers,
    ) -> Option<KeyStep> {
        if !matches!(msg, WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR) {
            return None;
        }
        if self.drops {
            self.characters.forget();
            return Some(KeyStep::Stop);
        }
        Some(match self.characters.take(msg, wparam, lparam)? {
            CharacterStep::Typed {
                character,
                repeat,
                system,
            } => KeyStep::App(if system {
                system_character_event(character, mods, repeat)
            } else {
                let mods = if self.sent {
                    Modifiers::default()
                } else {
                    mods
                };
                character_event(character, mods, repeat)
            }),
            CharacterStep::Waiting => KeyStep::Stop,
            CharacterStep::Refused => KeyStep::PassOn,
        })
    }

    /// The focus went to another field, or left one: a kept half does not join what is typed
    /// there. The shell calls it whenever the focused field changes ([`Characters::forget`]).
    pub(crate) fn field_changed(&mut self) {
        self.characters.forget();
    }

    /// Forgets the last key and a kept half: the window lost the focus, so neither the key's
    /// release nor the half's partner is coming.
    pub(crate) fn clear(&mut self) {
        self.drops = false;
        self.sent = false;
        self.characters.forget();
    }
}
