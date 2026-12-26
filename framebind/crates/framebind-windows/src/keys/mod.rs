//! What a key press is: the table from virtual keys to [`Key`], the modifiers, and in [`route`]
//! which of the text service, the app and Windows gets it.
//!
//! A key with a character of its own has no row: Windows makes the character from the user's
//! layout and sends it as `WM_CHAR`, or as `WM_SYSCHAR` with Alt, which becomes a
//! [`character_event`] or a [`system_character_event`]. A key with Ctrl is the exception, since
//! its `WM_CHAR` is a control character or none: a letter or digit is read from its virtual key,
//! and any other key from its [`base_character`].
//!
//! Ctrl and Alt together are AltGr. What they type is text, and a key they type nothing with
//! reaches the app only when it has a row.

use framebind_core::{Key, KeyEvent, Modifiers};
use framebind_host::key_codes::function_key;

pub(crate) mod route;

#[cfg(test)]
mod tests;

/// The virtual keys of the table, under their Win32 names.
const VK_BACK: u16 = 0x08;
const VK_TAB: u16 = 0x09;
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_PRIOR: u16 = 0x21;
const VK_NEXT: u16 = 0x22;
const VK_END: u16 = 0x23;
const VK_HOME: u16 = 0x24;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_INSERT: u16 = 0x2D;
const VK_DELETE: u16 = 0x2E;
const VK_APPS: u16 = 0x5D;
const VK_F1: u16 = 0x70;
const VK_F10: u16 = 0x79;
const VK_F24: u16 = 0x87;
/// The key of a character a program sends (`SendInput` with `KEYEVENTF_UNICODE`).
const VK_PACKET: u16 = 0xE7;
/// The digits' and the letters' virtual keys are their ASCII codes and have no Win32 name.
const DIGIT_0: u16 = 0x30;
const DIGIT_9: u16 = 0x39;
const LETTER_A: u16 = 0x41;
const LETTER_Z: u16 = 0x5A;

/// The bit of `MapVirtualKeyExW`'s answer that says the key is a dead one, such as an accent.
const DEAD_KEY_BIT: u32 = 1 << 31;

/// The character a key types with nothing held, in lower case: what a shortcut names it by.
/// `mapped` is the answer of `MapVirtualKeyExW(virtual_key, MAPVK_VK_TO_CHAR, layout)`, with
/// `layout` from `GetKeyboardLayout(0)`, the layout of the calling thread.
///
/// A dead key counts as its character: on the US-International layout the apostrophe is dead.
/// `None` for a key that types nothing (0), for a control character, whose key has a row, and
/// for a number that is no character.
pub(crate) fn base_character(mapped: u32) -> Option<char> {
    let unit = u16::try_from(mapped & !DEAD_KEY_BIT).ok()?;
    let character = char::from_u32(u32::from(unit))?;
    (!character.is_control()).then(|| lower_case(character))
}

/// `character` in lower case, or itself where its lower case is more than one character.
fn lower_case(character: char) -> char {
    let mut lower = character.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => character,
    }
}

/// The key of `virtual_key` pressed with `mods`, or `None` for a key the app has no name for (a
/// lone modifier) and for one whose character comes as a character message. `base` is the key's
/// [`base_character`], which counts with Ctrl only.
///
/// Shift+F10 is the context-menu key. Ctrl and Alt together are AltGr, which types a character
/// and is no shortcut.
pub(crate) fn key_of(virtual_key: u16, mods: Modifiers, base: Option<char>) -> Option<Key> {
    Some(match virtual_key {
        VK_BACK => Key::Backspace,
        VK_TAB => Key::Tab,
        VK_RETURN => Key::Enter,
        VK_ESCAPE => Key::Escape,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_END => Key::End,
        VK_HOME => Key::Home,
        VK_LEFT => Key::Left,
        VK_UP => Key::Up,
        VK_RIGHT => Key::Right,
        VK_DOWN => Key::Down,
        VK_INSERT => Key::Insert,
        VK_DELETE => Key::Delete,
        VK_APPS => Key::ContextMenu,
        VK_F10 if mods.shift => Key::ContextMenu,
        VK_F1..=VK_F24 => function_key(u32::from(virtual_key - VK_F1) + 1)?,
        DIGIT_0..=DIGIT_9 | LETTER_A..=LETTER_Z if mods.ctrl && !mods.alt => {
            let character = char::from(u8::try_from(virtual_key).ok()?);
            Key::Char(character.to_ascii_lowercase())
        }
        _ if mods.ctrl && !mods.alt => Key::Char(base?),
        _ => return None,
    })
}

/// The modifiers from `GetKeyState` of Shift, Ctrl, Alt, the left and the right Windows key, in
/// that order. A state's high bit says the key is down; its low bit says it is toggled.
pub(crate) fn modifiers(states: [i16; 5]) -> Modifiers {
    let [shift, ctrl, alt, left_windows, right_windows] = states.map(i16::is_negative);
    Modifiers {
        shift,
        ctrl,
        alt,
        meta: left_windows || right_windows,
    }
}

/// The key event of a typed `character` with `mods` held. Ctrl and Alt together are AltGr: the
/// layout has applied both to the character, so the event has neither, or a field would take it
/// for a shortcut.
pub(crate) fn character_event(character: char, mods: Modifiers, repeat: bool) -> KeyEvent {
    let mods = if mods.ctrl && mods.alt {
        Modifiers {
            ctrl: false,
            alt: false,
            ..mods
        }
    } else {
        mods
    };
    KeyEvent::new(Key::Char(character), mods).with_repeat(repeat)
}

/// The key event of a system `character` with `mods` held: Alt with the character, in lower case
/// so that Caps Lock changes no shortcut, as with Ctrl.
pub(crate) fn system_character_event(character: char, mods: Modifiers, repeat: bool) -> KeyEvent {
    let mods = Modifiers { alt: true, ..mods };
    KeyEvent::new(Key::Char(lower_case(character)), mods).with_repeat(repeat)
}
