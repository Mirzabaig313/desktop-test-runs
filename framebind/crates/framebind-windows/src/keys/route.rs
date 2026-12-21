//! Who gets a key (desktop spec §8.1, item 5): the text service first, then the app, then
//! Windows. The characters Windows makes of a key the app took are dropped, so Backspace and
//! Enter never act twice.

use framebind_core::{Key, KeyEvent, Modifiers};

use super::{character_event, key_of, system_character_event};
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
    characters: Characters,
}

impl KeyRoute {
    pub(crate) fn new() -> KeyRoute {
        KeyRoute {
            drops: false,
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
        if eaten {
            return KeyStep::Stop;
        }
        if message.released {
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

    /// The step of a character message with `mods` held, where `field_focused` says whether a
    /// text field takes the keys (`App::input_config` answers one). `None` for another message, and for a dead key's, whose
    /// character comes later: both go to `DefWindowProcW`.
    ///
    /// A character typed with Alt goes to the app only while no field has the focus. A focused
    /// field types a character with Alt as text, since another platform's keyboard makes
    /// accented letters that way; here it is a shortcut, and Alt+Space is the window menu's. So
    /// it goes to Windows, and an app's Alt shortcuts rest while a field has the focus.
    pub(crate) fn character(
        &mut self,
        msg: u32,
        wparam: usize,
        lparam: isize,
        mods: Modifiers,
        field_focused: bool,
    ) -> Option<KeyStep> {
        if !matches!(msg, WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR) {
            return None;
        }
        if self.drops {
            self.characters.forget();
            return Some(KeyStep::Stop);
        }
        Some(match self.characters.take(msg, wparam, lparam)? {
            CharacterStep::Typed { system: true, .. } if field_focused => KeyStep::PassOn,
            CharacterStep::Typed {
                character,
                repeat,
                system,
            } => KeyStep::App(if system {
                system_character_event(character, mods, repeat)
            } else {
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
        self.characters.forget();
    }
}
