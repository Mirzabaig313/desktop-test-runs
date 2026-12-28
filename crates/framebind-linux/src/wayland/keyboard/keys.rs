//! Maps keysyms to the app's keys.
//!
//! The numbers are from `xkbcommon/xkbcommon-keysyms.h`. `xkb::layout` checks them against the
//! bindings.

use framebind_core::{Key, KeyCode, KeyEvent, Modifiers};
use framebind_host::key_codes::{evdev_key_code, function_key};

use super::PressedKey;

pub(crate) const ISO_LEVEL3_SHIFT: u32 = 0xfe03;
pub(crate) const ISO_LEFT_TAB: u32 = 0xfe20;
pub(crate) const ISO_ENTER: u32 = 0xfe34;
pub(crate) const DEAD_GRAVE: u32 = 0xfe50;
pub(crate) const DEAD_ACUTE: u32 = 0xfe51;
pub(crate) const DEAD_CIRCUMFLEX: u32 = 0xfe52;
pub(crate) const DEAD_CURRENCY: u32 = 0xfe6f;
pub(crate) const DEAD_GREEK: u32 = 0xfe8c;
pub(crate) const BACKSPACE: u32 = 0xff08;
pub(crate) const TAB: u32 = 0xff09;
pub(crate) const RETURN: u32 = 0xff0d;
pub(crate) const ESCAPE: u32 = 0xff1b;
pub(crate) const MULTI_KEY: u32 = 0xff20;
pub(crate) const HOME: u32 = 0xff50;
pub(crate) const LEFT: u32 = 0xff51;
pub(crate) const UP: u32 = 0xff52;
pub(crate) const RIGHT: u32 = 0xff53;
pub(crate) const DOWN: u32 = 0xff54;
pub(crate) const PRIOR: u32 = 0xff55;
pub(crate) const NEXT: u32 = 0xff56;
pub(crate) const END: u32 = 0xff57;
pub(crate) const INSERT: u32 = 0xff63;
pub(crate) const MENU: u32 = 0xff67;
pub(crate) const KP_SPACE: u32 = 0xff80;
pub(crate) const KP_TAB: u32 = 0xff89;
pub(crate) const KP_ENTER: u32 = 0xff8d;
pub(crate) const KP_HOME: u32 = 0xff95;
pub(crate) const KP_LEFT: u32 = 0xff96;
pub(crate) const KP_UP: u32 = 0xff97;
pub(crate) const KP_RIGHT: u32 = 0xff98;
pub(crate) const KP_DOWN: u32 = 0xff99;
pub(crate) const KP_PRIOR: u32 = 0xff9a;
pub(crate) const KP_NEXT: u32 = 0xff9b;
pub(crate) const KP_END: u32 = 0xff9c;
pub(crate) const KP_INSERT: u32 = 0xff9e;
pub(crate) const KP_DELETE: u32 = 0xff9f;
pub(crate) const KP_0: u32 = 0xffb0;
pub(crate) const KP_EQUAL: u32 = 0xffbd;
pub(crate) const F1: u32 = 0xffbe;
pub(crate) const F10: u32 = 0xffc7;
pub(crate) const F24: u32 = 0xffd5;
pub(crate) const SHIFT_L: u32 = 0xffe1;
pub(crate) const CONTROL_L: u32 = 0xffe3;
pub(crate) const ALT_L: u32 = 0xffe9;
pub(crate) const DELETE: u32 = 0xffff;

/// The app's event for a key, or `None` for a lone modifier, a dead key or a media key.
///
/// With Ctrl, Alt or the logo key the character is the one shortcuts use ([`shortcut_character`]).
/// AltGr does not count, because it types text. A keypad key that Shift changed carries no Shift.
/// With Num Lock on, Shift and keypad 0 is Insert, and Shift+Insert would paste.
pub(super) fn event_of(pressed: &PressedKey, code: u32, mods: Modifiers) -> Option<KeyEvent> {
    let place = evdev_key_code(code);
    let key = match named_key(pressed.symbol, mods) {
        Some(key) => key,
        None if mods.ctrl || mods.alt || mods.meta => {
            Key::Char(shortcut_character(pressed, place)?)
        }
        None => Key::Char(typed_character(pressed)?),
    };
    let shift_used = pressed.shift_used && (KP_SPACE..=KP_EQUAL).contains(&pressed.symbol);
    let mods = Modifiers {
        // Layouts have a keysym of its own for Shift+Tab.
        shift: (mods.shift && !shift_used) || pressed.symbol == ISO_LEFT_TAB,
        ..mods
    };
    Some(KeyEvent::new(key, mods).with_code(place))
}

/// Whether a held `key` keeps repeating after the focus moved. Only keys that move the focus or the
/// caret do. Any other would act on an element it was not pressed in, perhaps a password field.
pub(super) fn moves_the_focus(key: Key) -> bool {
    matches!(
        key,
        Key::Tab
            | Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
    )
}

/// The key of a keysym that is not a character. Shift+F10 opens the context menu.
fn named_key(symbol: u32, mods: Modifiers) -> Option<Key> {
    Some(match symbol {
        BACKSPACE => Key::Backspace,
        TAB | KP_TAB | ISO_LEFT_TAB => Key::Tab,
        RETURN | KP_ENTER | ISO_ENTER => Key::Enter,
        ESCAPE => Key::Escape,
        DELETE | KP_DELETE => Key::Delete,
        INSERT | KP_INSERT => Key::Insert,
        HOME | KP_HOME => Key::Home,
        END | KP_END => Key::End,
        LEFT | KP_LEFT => Key::Left,
        RIGHT | KP_RIGHT => Key::Right,
        UP | KP_UP => Key::Up,
        DOWN | KP_DOWN => Key::Down,
        PRIOR | KP_PRIOR => Key::PageUp,
        NEXT | KP_NEXT => Key::PageDown,
        MENU => Key::ContextMenu,
        F10 if mods.shift => Key::ContextMenu,
        F1..=F24 => function_key(symbol - F1 + 1)?,
        _ => return None,
    })
}

/// `None` for a control character, whose key has a name.
fn typed_character(pressed: &PressedKey) -> Option<char> {
    pressed.character.filter(|c| !c.is_control())
}

/// The lower-case character that names a key in a shortcut.
///
/// A key of the digit row is its digit on every layout. On a Latin layout it is the character
/// without modifiers, so Ctrl+Ö is `ö`. On any other layout it is the US letter at that place, so
/// Ctrl+C copies on a Cyrillic layout.
fn shortcut_character(pressed: &PressedKey, place: KeyCode) -> Option<char> {
    if let Some(digit) = digit_at(place) {
        return Some(digit);
    }
    let by_place = if pressed.latin {
        None
    } else {
        letter_at(place)
    };
    by_place
        .or(pressed.base.filter(|c| !c.is_control()))
        .or_else(|| typed_character(pressed))
        .map(lower_case)
}

/// Whether most of the keys at the US letter places type ASCII letters. `base` gives a key's
/// character without modifiers for its evdev code.
pub(crate) fn holds_latin_letters(base: impl Fn(u32) -> Option<char>) -> bool {
    let (mut ascii, mut other) = (0_u32, 0_u32);
    for code in letter_places() {
        match base(code) {
            Some(c) if c.is_ascii_alphabetic() => ascii += 1,
            Some(c) if c.is_alphabetic() => other += 1,
            _ => {}
        }
    }
    ascii > other
}

/// The evdev codes of the letter keys on a US layout.
fn letter_places() -> impl Iterator<Item = u32> {
    /// `KEY_Q` and `KEY_M` in `linux/input-event-codes.h`. All letter keys are between them.
    const FIRST: u32 = 16;
    const LAST: u32 = 50;
    (FIRST..=LAST).filter(|code| letter_at(evdev_key_code(*code)).is_some())
}

fn digit_at(place: KeyCode) -> Option<char> {
    if place == KeyCode::DIGIT_0 {
        return Some('0');
    }
    let first = KeyCode::DIGIT_1.usage();
    nth_after(b'1', place.usage().checked_sub(first)?, 9)
}

/// The letter at `place` on a US layout.
fn letter_at(place: KeyCode) -> Option<char> {
    nth_after(b'a', place.usage().checked_sub(KeyCode::A.usage())?, 26)
}

/// The character `offset` places after `first`, if `offset` is below `count`.
fn nth_after(first: u8, offset: u16, count: u8) -> Option<char> {
    let offset = u8::try_from(offset).ok().filter(|offset| *offset < count)?;
    Some(char::from(first + offset))
}

/// `character` itself if its lower case has more than one character.
fn lower_case(character: char) -> char {
    let mut lower = character.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => character,
    }
}

/// The spacing form of each dead key from [`DEAD_GRAVE`] to [`DEAD_CURRENCY`], which libxkbcommon
/// does not give. NUL where Unicode has no fitting one.
const ACCENTS: [char; (DEAD_CURRENCY - DEAD_GRAVE + 1) as usize] = [
    '`', '´', '^', '~', '¯', '˘', '˙', '¨', '˚', '˝', 'ˇ', '¸', '˛', 'ͺ', '゛', '゜', '.', 'ˀ',
    'ʼ', '-', '᾽', '῾', '˵', '˳', 'ˍ', 'ꞈ', '˷', '\0', '\0', '\0', ',', '¤',
];

/// What a key shows while its sequence waits: the accent of a dead key, or its character. `None`
/// for a key such as Compose.
pub(super) fn waiting_character(pressed: &PressedKey) -> Option<char> {
    match pressed.symbol {
        DEAD_GRAVE..=DEAD_CURRENCY => {
            let accent = ACCENTS.get((pressed.symbol - DEAD_GRAVE) as usize).copied();
            accent.filter(|accent| *accent != '\0')
        }
        DEAD_GREEK => Some('µ'),
        _ => typed_character(pressed),
    }
}
