//! Maps virtual keys to [`Key`]. [`route`] decides who gets a key.
//!
//! A key that types a character is not in the table: Windows sends its character as `WM_CHAR`, or
//! as `WM_SYSCHAR` with Alt. With Ctrl held that would be a control character or nothing, so the
//! key is named by its virtual key or its [`base_character`].
//!
//! Ctrl and Alt together are AltGr, which types text and is no shortcut.

use framebind_core::{Key, KeyEvent, Modifiers};
use framebind_host::key_codes::function_key;

pub(crate) mod route;

#[cfg(test)]
mod tests;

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
/// The key of a character that a program sends (`SendInput` with `KEYEVENTF_UNICODE`).
pub(crate) const VK_PACKET: u16 = 0xE7;
/// The codes of digits and letters are their ASCII codes and have no Win32 name.
const DIGIT_0: u16 = 0x30;
const DIGIT_9: u16 = 0x39;
const LETTER_A: u16 = 0x41;
const LETTER_Z: u16 = 0x5A;

/// Set in the answer of `MapVirtualKeyExW` for a dead key, such as an accent.
const DEAD_KEY_BIT: u32 = 1 << 31;

/// The character a key types with nothing held, in lower case. Shortcuts name the key by it.
/// `mapped` is the answer of `MapVirtualKeyExW` for `MAPVK_VK_TO_CHAR`.
///
/// A dead key counts as its character: the apostrophe is one on the US-International layout. `None`
/// for a key that types nothing or a control character.
pub(crate) fn base_character(mapped: u32) -> Option<char> {
    let unit = u16::try_from(mapped & !DEAD_KEY_BIT).ok()?;
    let character = char::from_u32(u32::from(unit))?;
    (!character.is_control()).then(|| lower_case(character))
}

/// Leaves a character alone if its lower case is more than one character.
fn lower_case(character: char) -> char {
    let mut lower = character.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => character,
    }
}

/// The named key, or `None` for a lone modifier and for a key whose character comes in a message of
/// its own. `base` counts only with Ctrl. Shift+F10 is the context-menu key.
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

/// `states` are the answers of `GetKeyState` for Shift, Ctrl, Alt and the left and right Windows
/// keys. The high bit says that a key is down.
pub(crate) fn modifiers(states: [i16; 5]) -> Modifiers {
    let [shift, ctrl, alt, left_windows, right_windows] = states.map(i16::is_negative);
    Modifiers {
        shift,
        ctrl,
        alt,
        meta: left_windows || right_windows,
    }
}

/// The event of a typed character. The layout has already applied AltGr, so the event has neither
/// Ctrl nor Alt. A field would take it for a shortcut otherwise.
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

/// The event of a character typed with Alt. It is in lower case, so Caps Lock changes no shortcut.
pub(crate) fn system_character_event(character: char, mods: Modifiers, repeat: bool) -> KeyEvent {
    let mods = Modifiers { alt: true, ..mods };
    KeyEvent::new(Key::Char(lower_case(character)), mods).with_repeat(repeat)
}
