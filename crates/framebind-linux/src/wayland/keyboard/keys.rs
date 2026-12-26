//! What a key is for the app: the table from keysyms to [`Key`], the character of a shortcut,
//! and the accent a dead key shows while it waits.
//!
//! The numbers are those of `xkbcommon/xkbcommon-keysyms.h`; on Linux the build compares them
//! with the bindings' own (`xkb::layout`).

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

/// The event of `pressed`, the key with the evdev code `code`, with `mods` held, or `None` for a
/// key the app has no use for: a lone modifier, a dead key, a media key.
///
/// With Ctrl, Alt or the logo key held the character is the one a shortcut is named by, not the
/// one the key types ([`shortcut_character`]). AltGr is none of the three: what it makes is
/// text. A keypad key whose keysym Shift chose carries no Shift: with Num Lock on, Shift and
/// keypad 0 is Insert, not Shift+Insert, which pastes.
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
        // A layout gives Shift+Tab a keysym of its own, whatever made it.
        shift: (mods.shift && !shift_used) || pressed.symbol == ISO_LEFT_TAB,
        ..mods
    };
    Some(KeyEvent::new(key, mods).with_code(place))
}

/// Whether a held `key` goes on repeating after the focus moved: Tab and the keys that move the
/// focus or the caret, which move it themselves. Any other, a character, Enter, Space,
/// Backspace, Delete and Insert among them, would act on an element the user did not press it
/// in, which may be a password field.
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

/// The key of a keysym that is no character. Shift+F10 is the context-menu key.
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

/// The character `pressed` types now. A control character types nothing: its key has a name.
fn typed_character(pressed: &PressedKey) -> Option<char> {
    pressed.character.filter(|c| !c.is_control())
}

/// The character a shortcut names a key by, in lower case: a digit for a key of the digit row
/// on every layout; on a Latin layout ([`PressedKey::latin`]) what the key types with nothing
/// held, and never the place, so Ctrl+Ö on a Turkish F layout is `ö` and not the `x` at its
/// place; on any other the US letter at a letter place, so Ctrl+C copies on a Cyrillic layout,
/// and what the key types with nothing held elsewhere.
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

/// Whether a layout is Latin: the keys at the US layout's letter places hold more ASCII letters
/// than letters of other scripts with nothing held. `base` gives the character the key with an
/// evdev code has with nothing held. A layout with no letter there is not Latin. 26 calls.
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

/// The evdev codes of the US layout's letter places, `q` to `m`.
fn letter_places() -> impl Iterator<Item = u32> {
    /// `KEY_Q` and `KEY_M` in `linux/input-event-codes.h`: the letter places lie between them.
    const FIRST: u32 = 16;
    const LAST: u32 = 50;
    (FIRST..=LAST).filter(|code| letter_at(evdev_key_code(*code)).is_some())
}

/// The digit of a key of the digit row.
fn digit_at(place: KeyCode) -> Option<char> {
    if place == KeyCode::DIGIT_0 {
        return Some('0');
    }
    let first = KeyCode::DIGIT_1.usage();
    nth_after(b'1', place.usage().checked_sub(first)?, 9)
}

/// The letter a US layout has at `place`.
fn letter_at(place: KeyCode) -> Option<char> {
    nth_after(b'a', place.usage().checked_sub(KeyCode::A.usage())?, 26)
}

/// The character `offset` places after `first`, of `count` from it on.
fn nth_after(first: u8, offset: u16, count: u8) -> Option<char> {
    let offset = u8::try_from(offset).ok().filter(|offset| *offset < count)?;
    Some(char::from(first + offset))
}

/// `character` in lower case, or itself where its lower case is more than one character.
fn lower_case(character: char) -> char {
    let mut lower = character.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(lower), None) => lower,
        _ => character,
    }
}

/// The characters of the dead keys from [`DEAD_GRAVE`] to [`DEAD_CURRENCY`], which libxkbcommon
/// gives none for: the spacing form of each accent, and a NUL where Unicode has none that reads
/// as one.
const ACCENTS: [char; (DEAD_CURRENCY - DEAD_GRAVE + 1) as usize] = [
    '`', '´', '^', '~', '¯', '˘', '˙', '¨', '˚', '˝', 'ˇ', '¸', '˛', 'ͺ', '゛', '゜', '.', 'ˀ',
    'ʼ', '-', '᾽', '῾', '˵', '˳', 'ˍ', 'ꞈ', '˷', '\0', '\0', '\0', ',', '¤',
];

/// What `pressed` shows while the sequence it is in waits for its next key: the accent of a dead
/// key, or the character of any other. `None` for one that shows nothing, such as the Compose
/// key.
pub(super) fn waiting_character(pressed: &PressedKey) -> Option<char> {
    match pressed.symbol {
        DEAD_GRAVE..=DEAD_CURRENCY => {
            // In range, so the place is too.
            let accent = ACCENTS.get((pressed.symbol - DEAD_GRAVE) as usize).copied();
            accent.filter(|accent| *accent != '\0')
        }
        DEAD_GREEK => Some('µ'),
        _ => typed_character(pressed),
    }
}
