//! Who gets a key: the text service first, then the app, then Windows. The characters of a key that
//! was taken are dropped, so Backspace and Enter do not act twice.

use framebind_core::{Key, KeyEvent, Modifiers};

use super::{VK_PACKET, character_event, key_of, system_character_event};
use crate::messages::character::{
    CharacterStep, Characters, WM_CHAR, WM_DEADCHAR, WM_SYSCHAR, WM_SYSDEADCHAR,
};
use crate::messages::key::KeyMessage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyStep {
    /// Taken by the text service, or a character of a key that was already handled.
    Stop,
    /// The app gets it first. If it takes a key message, the shell calls [`KeyRoute::taken`].
    /// Otherwise the message goes on to Windows.
    App(KeyEvent),
    /// To `DefWindowProcW`.
    PassOn,
}

/// `drops` says that the characters of the last key are dropped.
#[derive(Debug)]
pub(crate) struct KeyRoute {
    drops: bool,
    /// The last key was `VK_PACKET`: its character is text a program sent.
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

    /// The step for a key message. `base` is the key's [`super::base_character`], and `eaten` says
    /// that the text service took the key.
    ///
    /// Each key message decides anew whether the characters after it are dropped. A release ends
    /// the drop, since a character without a key may follow. A key that reaches the app as its
    /// character (Ctrl+Space) drops them even if the app does not take it, so the app hears of a
    /// press once.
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
            // It has no key. Its character comes next.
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

    /// The step for a character message. `None` for any other message and for a dead key's, which
    /// go to `DefWindowProcW`.
    ///
    /// A character typed with Alt goes to the app as a shortcut. If the app does not take it,
    /// Windows gets it, and Alt+Space opens the window menu.
    ///
    /// A character a program sent gets no modifiers: the user may still hold the keys that started
    /// a password manager, and Ctrl+A or Ctrl+V would select or paste.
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

    /// Half a surrogate pair must not join what is typed into another field.
    pub(crate) fn field_changed(&mut self) {
        self.characters.forget();
    }

    /// The window lost the focus, so neither the key's release nor the pair's second half will
    /// come.
    pub(crate) fn clear(&mut self) {
        self.drops = false;
        self.sent = false;
        self.characters.forget();
    }
}
