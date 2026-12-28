//! The keyboard bridge's numbers: `EditorInfo` values, `KeyEvent` codes, and the op codes and
//! queries that `RustInputConnection` and `HostActivity` mirror.
//!
//! Everything from Kotlin is untrusted. Each function checks its values and returns `None` for one
//! it does not know, so the call changes nothing.

mod request;

use framebind_core::{
    Capitalize, EnterAction, ImeEdit, ImeText, InputConfig, InputKind, Key, MenuAction, Modifiers,
};
use framebind_host::utf16::decode_utf16;
pub use request::*;
use unicode_normalization::UnicodeNormalization;

/// `InputType` values.
pub const TYPE_CLASS_TEXT: i32 = 0x1;
pub const TYPE_CLASS_NUMBER: i32 = 0x2;
pub const TYPE_TEXT_FLAG_CAP_WORDS: i32 = 0x2000;
pub const TYPE_TEXT_FLAG_CAP_SENTENCES: i32 = 0x4000;
pub const TYPE_TEXT_FLAG_MULTI_LINE: i32 = 0x2_0000;
pub const TYPE_TEXT_FLAG_NO_SUGGESTIONS: i32 = 0x8_0000;
pub const TYPE_TEXT_VARIATION_URI: i32 = 0x10;
pub const TYPE_TEXT_VARIATION_EMAIL_ADDRESS: i32 = 0x20;
pub const TYPE_TEXT_VARIATION_PASSWORD: i32 = 0x80;
pub const TYPE_TEXT_VARIATION_VISIBLE_PASSWORD: i32 = 0x90;

/// `EditorInfo` actions and flags.
pub const IME_ACTION_UNSPECIFIED: i32 = 0;
pub const IME_ACTION_GO: i32 = 2;
pub const IME_ACTION_SEARCH: i32 = 3;
pub const IME_ACTION_SEND: i32 = 4;
pub const IME_ACTION_NEXT: i32 = 5;
pub const IME_ACTION_DONE: i32 = 6;
pub const IME_FLAG_NO_PERSONALIZED_LEARNING: i32 = 0x100_0000;
pub const IME_FLAG_NO_FULLSCREEN: i32 = 0x200_0000;
pub const IME_FLAG_NO_EXTRACT_UI: i32 = 0x1000_0000;
pub const IME_FLAG_NO_ENTER_ACTION: i32 = 0x4000_0000;

/// `KeyEvent` key codes.
pub const KEYCODE_DPAD_UP: i32 = 19;
pub const KEYCODE_DPAD_DOWN: i32 = 20;
pub const KEYCODE_DPAD_LEFT: i32 = 21;
pub const KEYCODE_DPAD_RIGHT: i32 = 22;
pub const KEYCODE_DPAD_CENTER: i32 = 23;
pub const KEYCODE_A: i32 = 29;
// The host reads these as characters with Ctrl; only the tests send them.
#[cfg(test)]
pub const KEYCODE_C: i32 = 31;
#[cfg(test)]
pub const KEYCODE_V: i32 = 50;
#[cfg(test)]
pub const KEYCODE_X: i32 = 52;
pub const KEYCODE_Z: i32 = 54;
pub const KEYCODE_TAB: i32 = 61;
pub const KEYCODE_ENTER: i32 = 66;
pub const KEYCODE_DEL: i32 = 67;
pub const KEYCODE_MENU: i32 = 82;
pub const KEYCODE_PAGE_UP: i32 = 92;
pub const KEYCODE_PAGE_DOWN: i32 = 93;
pub const KEYCODE_ESCAPE: i32 = 111;
pub const KEYCODE_FORWARD_DEL: i32 = 112;
pub const KEYCODE_MOVE_HOME: i32 = 122;
pub const KEYCODE_MOVE_END: i32 = 123;
pub const KEYCODE_F10: i32 = 140;
pub const KEYCODE_NUMPAD_ENTER: i32 = 160;

/// Pressed between a dead key and its letter, these leave the accent held.
const MODIFIER_KEYS: [i32; 14] = [
    57, 58, // ALT_LEFT, ALT_RIGHT
    59, 60, // SHIFT_LEFT, SHIFT_RIGHT
    63, // SYM
    78, // NUM
    113, 114, // CTRL_LEFT, CTRL_RIGHT
    115, 116, // CAPS_LOCK, SCROLL_LOCK
    117, 118, // META_LEFT, META_RIGHT
    119, // FUNCTION
    143, // NUM_LOCK
];

/// `KeyEvent.getMetaState()` bits.
pub const META_SHIFT_ON: i32 = 0x1;
pub const META_ALT_ON: i32 = 0x2;
pub const META_CTRL_ON: i32 = 0x1000;
pub const META_META_ON: i32 = 0x1_0000;

/// `KeyCharacterMap.COMBINING_ACCENT`, the sign bit: set in `getUnicodeChar`'s answer for a dead
/// key. The other bits are its spacing accent.
pub const COMBINING_ACCENT: i32 = i32::MIN;
pub const COMBINING_ACCENT_MASK: i32 = i32::MAX;

/// Bits of `nativeKey`'s answer: the app took the key, and a frame is wanted. A held accent can
/// want a frame for a key that goes on to the platform, such as Escape.
pub const KEY_HANDLED: i32 = 1;
pub const KEY_FRAME: i32 = 2;

/// `nativeImeEdit` op codes.
pub const OP_COMMIT: i32 = 0;
pub const OP_COMPOSE: i32 = 1;
pub const OP_COMPOSE_REGION: i32 = 2;
pub const OP_FINISH_COMPOSING: i32 = 3;
pub const OP_DELETE_SURROUNDING: i32 = 4;
pub const OP_DELETE_SURROUNDING_CODE_POINTS: i32 = 5;
pub const OP_SET_SELECTION: i32 = 6;
pub const OP_BEGIN_BATCH: i32 = 7;
pub const OP_END_BATCH: i32 = 8;
/// `a` is the `EditorInfo.IME_ACTION_*`.
pub const OP_ACTION: i32 = 9;
/// `a` is a `MENU_*` value.
pub const OP_MENU: i32 = 10;
/// The platform made a new connection: finishes composing and closes any batch the old one left
/// open.
pub const OP_RESET: i32 = 11;

/// `OP_MENU`'s `a`: `android.R.id.cut`, `copy`, `paste` and `selectAll`.
pub const MENU_CUT: i32 = 0;
pub const MENU_COPY: i32 = 1;
pub const MENU_PASTE: i32 = 2;
pub const MENU_SELECT_ALL: i32 = 3;

/// `nativeImeText`'s `which`.
pub const TEXT_BEFORE: i32 = 0;
pub const TEXT_AFTER: i32 = 1;
pub const TEXT_SELECTED: i32 = 2;

/// The most one text query answers with, in UTF-16 units. A larger `n` is capped.
pub const MAX_QUERY_UNITS: usize = 32 * 1024;

/// What a field with `config` asks of the keyboard: `(inputType, imeOptions)`.
///
/// A secret never allows suggestions or learning, whatever the config says. Enter in a multiline
/// field types a newline, as in Android's `TextView`.
pub fn editor_info(config: &InputConfig) -> (i32, i32) {
    let caps = match config.capitalize {
        Capitalize::None => 0,
        Capitalize::Sentences => TYPE_TEXT_FLAG_CAP_SENTENCES,
        Capitalize::Words => TYPE_TEXT_FLAG_CAP_WORDS,
    };
    let suggest = if config.suggestions {
        0
    } else {
        TYPE_TEXT_FLAG_NO_SUGGESTIONS
    };
    let mut options = IME_FLAG_NO_EXTRACT_UI | IME_FLAG_NO_FULLSCREEN | action_code(config.action);
    let input = match config.kind {
        InputKind::Text => TYPE_CLASS_TEXT | caps | suggest,
        InputKind::Multiline => {
            options |= IME_FLAG_NO_ENTER_ACTION;
            TYPE_CLASS_TEXT | TYPE_TEXT_FLAG_MULTI_LINE | caps | suggest
        }
        InputKind::Email => TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_EMAIL_ADDRESS | suggest,
        InputKind::Url => TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_URI | suggest,
        InputKind::Number => TYPE_CLASS_NUMBER,
        InputKind::Secret { revealed } => {
            options |= IME_FLAG_NO_PERSONALIZED_LEARNING;
            let variation = if revealed {
                TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
            } else {
                TYPE_TEXT_VARIATION_PASSWORD
            };
            TYPE_CLASS_TEXT | variation | TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
    };
    (input, options)
}

fn action_code(a: EnterAction) -> i32 {
    match a {
        EnterAction::Default => IME_ACTION_UNSPECIFIED,
        EnterAction::Done => IME_ACTION_DONE,
        EnterAction::Next => IME_ACTION_NEXT,
        EnterAction::Go => IME_ACTION_GO,
        EnterAction::Search => IME_ACTION_SEARCH,
        EnterAction::Send => IME_ACTION_SEND,
    }
}

/// `None` for `IME_ACTION_NONE`, `IME_ACTION_PREVIOUS` and custom codes.
fn enter_action(code: i32) -> Option<EnterAction> {
    Some(match code {
        IME_ACTION_UNSPECIFIED => EnterAction::Default,
        IME_ACTION_DONE => EnterAction::Done,
        IME_ACTION_NEXT => EnterAction::Next,
        IME_ACTION_GO => EnterAction::Go,
        IME_ACTION_SEARCH => EnterAction::Search,
        IME_ACTION_SEND => EnterAction::Send,
        _ => return None,
    })
}

/// One `nativeImeEdit` call as an edit. `None` for an unknown op, action or menu item, a negative
/// count or offset, and text that is missing, too long or not valid UTF-16. Only the cursor of a
/// commit or compose may be negative. Values an op does not use are ignored.
pub fn ime_edit(op: i32, text: Option<&[u16]>, a: i32, b: i32) -> Option<ImeEdit> {
    let count = |v: i32| usize::try_from(v).ok();
    let text = || text.and_then(decode_utf16);
    Some(match op {
        OP_COMMIT => ImeEdit::Commit {
            text: text()?,
            cursor: a,
        },
        OP_COMPOSE => ImeEdit::Compose {
            text: text()?,
            cursor: a,
        },
        OP_COMPOSE_REGION => ImeEdit::ComposeRegion {
            start: count(a)?,
            end: count(b)?,
        },
        OP_FINISH_COMPOSING => ImeEdit::FinishComposing,
        OP_DELETE_SURROUNDING => ImeEdit::DeleteSurrounding {
            before: count(a)?,
            after: count(b)?,
        },
        OP_DELETE_SURROUNDING_CODE_POINTS => ImeEdit::DeleteSurroundingCodePoints {
            before: count(a)?,
            after: count(b)?,
        },
        OP_SET_SELECTION => ImeEdit::SetSelection {
            start: count(a)?,
            end: count(b)?,
        },
        OP_BEGIN_BATCH => ImeEdit::BeginBatch,
        OP_END_BATCH => ImeEdit::EndBatch,
        OP_RESET => ImeEdit::Reset,
        OP_ACTION => ImeEdit::Action(enter_action(a)?),
        OP_MENU => ImeEdit::Menu(match a {
            MENU_CUT => MenuAction::Cut,
            MENU_COPY => MenuAction::Copy,
            MENU_PASTE => MenuAction::Paste,
            MENU_SELECT_ALL => MenuAction::SelectAll,
            _ => return None,
        }),
        _ => return None,
    })
}

/// One `nativeImeText` query. `None` for an unknown `which` or a negative `n`.
pub fn ime_text(which: i32, n: i32) -> Option<ImeText> {
    let n = || usize::try_from(n).ok().map(|n| n.min(MAX_QUERY_UNITS));
    Some(match which {
        TEXT_BEFORE => ImeText::Before(n()?),
        TEXT_AFTER => ImeText::After(n()?),
        TEXT_SELECTED => ImeText::Selected,
        _ => return None,
    })
}

/// A `KeyEvent` as a key, from its key code, meta state and `getUnicodeChar(metaState)`.
///
/// Ctrl with a letter is read from the key code, as some layouts give no character with Ctrl.
/// `None` for keys the app has no name for, such as Back, and for a dead key, which [`DeadKeys`]
/// takes first.
pub fn key(key_code: i32, meta_state: i32, unicode_char: i32) -> Option<(Key, Modifiers)> {
    let mods = Modifiers {
        shift: meta_state & META_SHIFT_ON != 0,
        ctrl: meta_state & META_CTRL_ON != 0,
        alt: meta_state & META_ALT_ON != 0,
        meta: meta_state & META_META_ON != 0,
    };
    let key = match key_code {
        KEYCODE_DEL => Key::Backspace,
        KEYCODE_FORWARD_DEL => Key::Delete,
        KEYCODE_ENTER | KEYCODE_NUMPAD_ENTER | KEYCODE_DPAD_CENTER => Key::Enter,
        KEYCODE_TAB => Key::Tab,
        KEYCODE_ESCAPE => Key::Escape,
        KEYCODE_DPAD_LEFT => Key::Left,
        KEYCODE_DPAD_RIGHT => Key::Right,
        KEYCODE_DPAD_UP => Key::Up,
        KEYCODE_DPAD_DOWN => Key::Down,
        KEYCODE_MOVE_HOME => Key::Home,
        KEYCODE_MOVE_END => Key::End,
        KEYCODE_PAGE_UP => Key::PageUp,
        KEYCODE_PAGE_DOWN => Key::PageDown,
        KEYCODE_MENU => Key::ContextMenu,
        KEYCODE_F10 if mods.shift => Key::ContextMenu,
        KEYCODE_A..=KEYCODE_Z if mods.ctrl => {
            let offset = u8::try_from(key_code - KEYCODE_A).ok()?;
            Key::Char(char::from(b'a' + offset))
        }
        _ => {
            // Negative for a dead key, 0 for no character.
            let c = char::from_u32(u32::try_from(unicode_char).ok()?)?;
            if c.is_control() {
                return None;
            }
            Key::Char(c)
        }
    };
    Some((key, mods))
}

/// A hardware keyboard's dead keys, composed as Android's `TextView` does.
///
/// A dead key is held, and the next character combines with it: ´ then e gives é. Space, or the
/// same dead key again, gives the accent itself. When they do not combine, the accent goes in on
/// its own, then the key. A plain Backspace takes the accent back. Ctrl and Meta shortcuts never
/// combine.
#[derive(Debug, Default)]
pub struct DeadKeys {
    held: Option<char>,
}

/// What the host does with one key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeadStep {
    /// Handle the key as it came.
    Key,
    /// Put `commit`, an accent held before that did not combine, into the text. Then show `accent`
    /// as composing text.
    Hold { commit: Option<char>, accent: char },
    /// Replace the held accent with this character. The press is done.
    Commit(char),
    /// Put the held accent into the text, then handle the key.
    AccentThenKey(char),
    /// Take the held accent out. The press is done.
    Cancel,
    /// A held dead key repeats: do nothing.
    Repeat,
}

impl DeadKeys {
    pub fn held(&self) -> Option<char> {
        self.held
    }

    /// Drops the held accent and returns it.
    pub fn forget(&mut self) -> Option<char> {
        self.held.take()
    }

    /// One key press, with [`key`]'s values. Without a focused `field` nothing is held.
    pub fn press(
        &mut self,
        key_code: i32,
        meta_state: i32,
        unicode_char: i32,
        repeat: bool,
        field: bool,
    ) -> DeadStep {
        if MODIFIER_KEYS.contains(&key_code) {
            return DeadStep::Key;
        }
        if unicode_char & COMBINING_ACCENT != 0 {
            let accent = u32::try_from(unicode_char & COMBINING_ACCENT_MASK)
                .ok()
                .and_then(char::from_u32)
                .filter(|c| !c.is_control());
            let Some(accent) = accent else {
                return DeadStep::Key;
            };
            if repeat && self.held.is_some() {
                return DeadStep::Repeat;
            }
            if !field {
                self.held = None;
                return DeadStep::Key;
            }
            return match self.held.take() {
                Some(held) => match dead_char(held, accent) {
                    Some(c) => DeadStep::Commit(c),
                    None => {
                        self.held = Some(accent);
                        DeadStep::Hold {
                            commit: Some(held),
                            accent,
                        }
                    }
                },
                None => {
                    self.held = Some(accent);
                    DeadStep::Hold {
                        commit: None,
                        accent,
                    }
                }
            };
        }
        let Some(held) = self.held.take() else {
            return DeadStep::Key;
        };
        let shortcut = meta_state & (META_CTRL_ON | META_META_ON) != 0;
        let c = u32::try_from(unicode_char)
            .ok()
            .and_then(char::from_u32)
            .filter(|c| !c.is_control() && !shortcut);
        if let Some(composed) = c.and_then(|c| dead_char(held, c)) {
            return DeadStep::Commit(composed);
        }
        let plain = meta_state & (META_SHIFT_ON | META_CTRL_ON | META_ALT_ON | META_META_ON) == 0;
        if key_code == KEYCODE_DEL && plain {
            return DeadStep::Cancel;
        }
        DeadStep::AccentThenKey(held)
    }
}

/// `KeyCharacterMap.getDeadChar`: what the spacing accent `accent` and then `c` give, or `None`
/// when they do not combine.
pub fn dead_char(accent: char, c: char) -> Option<char> {
    if c == accent || c == ' ' {
        return Some(accent);
    }
    let mark = combining_mark(accent)?;
    if mark == STROKE
        && let Some(&(_, stroked)) = STROKED.iter().find(|&&(base, _)| base == c)
    {
        return Some(stroked);
    }
    let mut composed = [c, mark].into_iter().nfc();
    let first = composed.next()?;
    composed.next().is_none().then_some(first)
}

/// The combining stroke, which NFC never composes.
const STROKE: char = '\u{0335}';

/// From AOSP's `KeyCharacterMap.addDeadKey`.
const STROKED: [(char, char); 14] = [
    ('D', '\u{0110}'),
    ('G', '\u{01E4}'),
    ('H', '\u{0126}'),
    ('I', '\u{0197}'),
    ('L', '\u{0141}'),
    ('O', '\u{00D8}'),
    ('T', '\u{0166}'),
    ('d', '\u{0111}'),
    ('g', '\u{01E5}'),
    ('h', '\u{0127}'),
    ('i', '\u{0268}'),
    ('l', '\u{0142}'),
    ('o', '\u{00F8}'),
    ('t', '\u{0167}'),
];

/// The combining mark of a spacing accent, from AOSP's `sAccentToCombining` and its legacy entries.
fn combining_mark(accent: char) -> Option<char> {
    Some(match accent {
        '\u{02CB}' | '`' => '\u{0300}',
        '\u{00B4}' | '\'' => '\u{0301}',
        '\u{02C6}' | '^' => '\u{0302}',
        '\u{02DC}' | '~' => '\u{0303}',
        '\u{00AF}' => '\u{0304}',
        '\u{02D8}' => '\u{0306}',
        '\u{02D9}' => '\u{0307}',
        '\u{00A8}' | '"' => '\u{0308}',
        '\u{02C0}' => '\u{0309}',
        '\u{02DA}' => '\u{030A}',
        '\u{02DD}' => '\u{030B}',
        '\u{02C7}' => '\u{030C}',
        '\u{02BB}' => '\u{0312}',
        '\u{1FBD}' => '\u{0313}',
        '\u{02BD}' => '\u{0314}',
        '\u{02BC}' => '\u{0315}',
        '.' => '\u{0323}',
        '\u{00B8}' => '\u{0327}',
        '\u{02DB}' => '\u{0328}',
        '\u{02CC}' => '\u{0329}',
        '\u{02CD}' => '\u{0331}',
        '-' => STROKE,
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
