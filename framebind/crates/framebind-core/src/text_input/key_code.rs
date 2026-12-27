//! The physical position of a key ([`KeyCode`]), one numbering for every platform.

use std::fmt;

/// The lowest usage of the keyboard page that names a key; the ones below it are the keyboard's
/// error codes.
const FIRST_USAGE: u16 = 0x04;
/// The highest usage of the keyboard page that names a key (the right Meta key).
const LAST_USAGE: u16 = 0xE7;
/// The page's second usage for the key beside Enter: an ISO keyboard sends it where a US one
/// sends [`KeyCode::BACKSLASH`].
const ISO_BACKSLASH_USAGE: u16 = 0x32;

/// Where a key is on the keyboard, whatever the layout types with it: [`KeyCode::A`] is the key
/// at the place of A on a US keyboard, which types Q on a French one. It is for what depends on
/// the place and not on the letter, such as a game's movement keys or a setting that gives a key
/// another job. [`Key`](crate::Key) is what the key types or does, and is what most shortcuts
/// want.
///
/// The number is the key's usage on the USB HID keyboard page, and the constants are named after
/// the W3C UI Events `code` values (`KeyA` is [`KeyCode::A`]). A key with no constant keeps its
/// number: compare two codes, or store [`KeyCode::usage`]. Check for [`KeyCode::UNKNOWN`] before
/// you save or compare a code, because every key with no place on the page has it.
///
/// A [claim](crate::BuildCx::on_key) reads it from [`KeyEvent::code`](crate::KeyEvent::code):
///
/// ```
/// use framebind_core::{KeyCode, KeyEvent};
///
/// /// The step of a game's movement keys: W, A, S and D by their places, on any layout.
/// fn step(event: KeyEvent) -> Option<(i32, i32)> {
///     Some(match event.code {
///         KeyCode::W => (0, -1),
///         KeyCode::A => (-1, 0),
///         KeyCode::S => (0, 1),
///         KeyCode::D => (1, 0),
///         _ => return None,
///     })
/// }
/// # use framebind_core::{Key, Modifiers};
/// # let french = KeyEvent::new(Key::Char('q'), Modifiers::default()).with_code(KeyCode::A);
/// # assert_eq!(step(french), Some((-1, 0)));
/// # assert_eq!(step(KeyEvent::new(Key::Char('a'), Modifiers::default())), None);
/// ```
///
/// A code tells what was typed as well as the character does, so its `Debug` prints
/// `KeyCode(_)`. The number of a key pressed in a password field must stay out of logs too.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyCode(u16);

impl fmt::Debug for KeyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyCode(_)")
    }
}

impl KeyCode {
    /// The code of `usage`, a number of the USB HID keyboard page: 0x04 to 0xE7, or
    /// [`KeyCode::UNKNOWN`] for any other.
    ///
    /// 0x32, the key beside Enter on an ISO keyboard, gives [`KeyCode::BACKSLASH`] (0x31): not
    /// every platform tells the two apart, and one key keeps one code on all of them.
    #[must_use]
    pub const fn from_usage(usage: u16) -> KeyCode {
        if usage < FIRST_USAGE || usage > LAST_USAGE {
            return KeyCode::UNKNOWN;
        }
        if usage == ISO_BACKSLASH_USAGE {
            return KeyCode::BACKSLASH;
        }
        KeyCode(usage)
    }

    /// The key's usage on the USB HID keyboard page, the same on every platform, so a saved one
    /// names the same key on each; 0 for [`KeyCode::UNKNOWN`].
    ///
    /// The number tells what was typed as well as the character does: keep it out of logs.
    #[must_use]
    pub const fn usage(self) -> u16 {
        self.0
    }

    /// No position: the platform gave none, or one that no key of the keyboard page has.
    pub const UNKNOWN: KeyCode = KeyCode(0);
    /// The A key.
    pub const A: KeyCode = KeyCode(0x04);
    /// The B key.
    pub const B: KeyCode = KeyCode(0x05);
    /// The C key.
    pub const C: KeyCode = KeyCode(0x06);
    /// The D key.
    pub const D: KeyCode = KeyCode(0x07);
    /// The E key.
    pub const E: KeyCode = KeyCode(0x08);
    /// The F key.
    pub const F: KeyCode = KeyCode(0x09);
    /// The G key.
    pub const G: KeyCode = KeyCode(0x0A);
    /// The H key.
    pub const H: KeyCode = KeyCode(0x0B);
    /// The I key.
    pub const I: KeyCode = KeyCode(0x0C);
    /// The J key.
    pub const J: KeyCode = KeyCode(0x0D);
    /// The K key.
    pub const K: KeyCode = KeyCode(0x0E);
    /// The L key.
    pub const L: KeyCode = KeyCode(0x0F);
    /// The M key.
    pub const M: KeyCode = KeyCode(0x10);
    /// The N key.
    pub const N: KeyCode = KeyCode(0x11);
    /// The O key.
    pub const O: KeyCode = KeyCode(0x12);
    /// The P key.
    pub const P: KeyCode = KeyCode(0x13);
    /// The Q key.
    pub const Q: KeyCode = KeyCode(0x14);
    /// The R key.
    pub const R: KeyCode = KeyCode(0x15);
    /// The S key.
    pub const S: KeyCode = KeyCode(0x16);
    /// The T key.
    pub const T: KeyCode = KeyCode(0x17);
    /// The U key.
    pub const U: KeyCode = KeyCode(0x18);
    /// The V key.
    pub const V: KeyCode = KeyCode(0x19);
    /// The W key.
    pub const W: KeyCode = KeyCode(0x1A);
    /// The X key.
    pub const X: KeyCode = KeyCode(0x1B);
    /// The Y key.
    pub const Y: KeyCode = KeyCode(0x1C);
    /// The Z key.
    pub const Z: KeyCode = KeyCode(0x1D);
    /// The 1 key of the digit row.
    pub const DIGIT_1: KeyCode = KeyCode(0x1E);
    /// The 2 key of the digit row.
    pub const DIGIT_2: KeyCode = KeyCode(0x1F);
    /// The 3 key of the digit row.
    pub const DIGIT_3: KeyCode = KeyCode(0x20);
    /// The 4 key of the digit row.
    pub const DIGIT_4: KeyCode = KeyCode(0x21);
    /// The 5 key of the digit row.
    pub const DIGIT_5: KeyCode = KeyCode(0x22);
    /// The 6 key of the digit row.
    pub const DIGIT_6: KeyCode = KeyCode(0x23);
    /// The 7 key of the digit row.
    pub const DIGIT_7: KeyCode = KeyCode(0x24);
    /// The 8 key of the digit row.
    pub const DIGIT_8: KeyCode = KeyCode(0x25);
    /// The 9 key of the digit row.
    pub const DIGIT_9: KeyCode = KeyCode(0x26);
    /// The 0 key of the digit row.
    pub const DIGIT_0: KeyCode = KeyCode(0x27);
    /// Enter (Return), in the letter block.
    pub const ENTER: KeyCode = KeyCode(0x28);
    /// Escape.
    pub const ESCAPE: KeyCode = KeyCode(0x29);
    /// Backspace (Delete on an Apple keyboard).
    pub const BACKSPACE: KeyCode = KeyCode(0x2A);
    /// Tab.
    pub const TAB: KeyCode = KeyCode(0x2B);
    /// The space bar.
    pub const SPACE: KeyCode = KeyCode(0x2C);
    /// The - key of the digit row.
    pub const MINUS: KeyCode = KeyCode(0x2D);
    /// The = key of the digit row.
    pub const EQUAL: KeyCode = KeyCode(0x2E);
    /// The \[ key.
    pub const BRACKET_LEFT: KeyCode = KeyCode(0x2F);
    /// The \] key.
    pub const BRACKET_RIGHT: KeyCode = KeyCode(0x30);
    /// The \ key.
    pub const BACKSLASH: KeyCode = KeyCode(0x31);
    /// The ; key.
    pub const SEMICOLON: KeyCode = KeyCode(0x33);
    /// The ' key.
    pub const QUOTE: KeyCode = KeyCode(0x34);
    /// The ` key, left of the 1 key.
    pub const BACKQUOTE: KeyCode = KeyCode(0x35);
    /// The , key.
    pub const COMMA: KeyCode = KeyCode(0x36);
    /// The . key.
    pub const PERIOD: KeyCode = KeyCode(0x37);
    /// The / key.
    pub const SLASH: KeyCode = KeyCode(0x38);
    /// Caps Lock.
    pub const CAPS_LOCK: KeyCode = KeyCode(0x39);
    /// The F1 key.
    pub const F1: KeyCode = KeyCode(0x3A);
    /// The F2 key.
    pub const F2: KeyCode = KeyCode(0x3B);
    /// The F3 key.
    pub const F3: KeyCode = KeyCode(0x3C);
    /// The F4 key.
    pub const F4: KeyCode = KeyCode(0x3D);
    /// The F5 key.
    pub const F5: KeyCode = KeyCode(0x3E);
    /// The F6 key.
    pub const F6: KeyCode = KeyCode(0x3F);
    /// The F7 key.
    pub const F7: KeyCode = KeyCode(0x40);
    /// The F8 key.
    pub const F8: KeyCode = KeyCode(0x41);
    /// The F9 key.
    pub const F9: KeyCode = KeyCode(0x42);
    /// The F10 key.
    pub const F10: KeyCode = KeyCode(0x43);
    /// The F11 key.
    pub const F11: KeyCode = KeyCode(0x44);
    /// The F12 key.
    pub const F12: KeyCode = KeyCode(0x45);
    /// Print Screen.
    pub const PRINT_SCREEN: KeyCode = KeyCode(0x46);
    /// Scroll Lock.
    pub const SCROLL_LOCK: KeyCode = KeyCode(0x47);
    /// Pause.
    pub const PAUSE: KeyCode = KeyCode(0x48);
    /// Insert.
    pub const INSERT: KeyCode = KeyCode(0x49);
    /// Home.
    pub const HOME: KeyCode = KeyCode(0x4A);
    /// Page Up.
    pub const PAGE_UP: KeyCode = KeyCode(0x4B);
    /// Forward Delete.
    pub const DELETE: KeyCode = KeyCode(0x4C);
    /// End.
    pub const END: KeyCode = KeyCode(0x4D);
    /// Page Down.
    pub const PAGE_DOWN: KeyCode = KeyCode(0x4E);
    /// The right arrow.
    pub const ARROW_RIGHT: KeyCode = KeyCode(0x4F);
    /// The left arrow.
    pub const ARROW_LEFT: KeyCode = KeyCode(0x50);
    /// The down arrow.
    pub const ARROW_DOWN: KeyCode = KeyCode(0x51);
    /// The up arrow.
    pub const ARROW_UP: KeyCode = KeyCode(0x52);
    /// Num Lock (Clear on an Apple keypad).
    pub const NUM_LOCK: KeyCode = KeyCode(0x53);
    /// The keypad's / key.
    pub const NUMPAD_DIVIDE: KeyCode = KeyCode(0x54);
    /// The keypad's * key.
    pub const NUMPAD_MULTIPLY: KeyCode = KeyCode(0x55);
    /// The keypad's - key.
    pub const NUMPAD_SUBTRACT: KeyCode = KeyCode(0x56);
    /// The keypad's + key.
    pub const NUMPAD_ADD: KeyCode = KeyCode(0x57);
    /// The keypad's Enter.
    pub const NUMPAD_ENTER: KeyCode = KeyCode(0x58);
    /// The keypad's 1 key.
    pub const NUMPAD_1: KeyCode = KeyCode(0x59);
    /// The keypad's 2 key.
    pub const NUMPAD_2: KeyCode = KeyCode(0x5A);
    /// The keypad's 3 key.
    pub const NUMPAD_3: KeyCode = KeyCode(0x5B);
    /// The keypad's 4 key.
    pub const NUMPAD_4: KeyCode = KeyCode(0x5C);
    /// The keypad's 5 key.
    pub const NUMPAD_5: KeyCode = KeyCode(0x5D);
    /// The keypad's 6 key.
    pub const NUMPAD_6: KeyCode = KeyCode(0x5E);
    /// The keypad's 7 key.
    pub const NUMPAD_7: KeyCode = KeyCode(0x5F);
    /// The keypad's 8 key.
    pub const NUMPAD_8: KeyCode = KeyCode(0x60);
    /// The keypad's 9 key.
    pub const NUMPAD_9: KeyCode = KeyCode(0x61);
    /// The keypad's 0 key.
    pub const NUMPAD_0: KeyCode = KeyCode(0x62);
    /// The keypad's decimal key.
    pub const NUMPAD_DECIMAL: KeyCode = KeyCode(0x63);
    /// The key between the left Shift and Z on an ISO keyboard.
    pub const INTL_BACKSLASH: KeyCode = KeyCode(0x64);
    /// The context-menu key.
    pub const CONTEXT_MENU: KeyCode = KeyCode(0x65);
    /// Power.
    pub const POWER: KeyCode = KeyCode(0x66);
    /// The keypad's = key.
    pub const NUMPAD_EQUAL: KeyCode = KeyCode(0x67);
    /// The F13 key.
    pub const F13: KeyCode = KeyCode(0x68);
    /// The F14 key.
    pub const F14: KeyCode = KeyCode(0x69);
    /// The F15 key.
    pub const F15: KeyCode = KeyCode(0x6A);
    /// The F16 key.
    pub const F16: KeyCode = KeyCode(0x6B);
    /// The F17 key.
    pub const F17: KeyCode = KeyCode(0x6C);
    /// The F18 key.
    pub const F18: KeyCode = KeyCode(0x6D);
    /// The F19 key.
    pub const F19: KeyCode = KeyCode(0x6E);
    /// The F20 key.
    pub const F20: KeyCode = KeyCode(0x6F);
    /// The F21 key.
    pub const F21: KeyCode = KeyCode(0x70);
    /// The F22 key.
    pub const F22: KeyCode = KeyCode(0x71);
    /// The F23 key.
    pub const F23: KeyCode = KeyCode(0x72);
    /// The F24 key.
    pub const F24: KeyCode = KeyCode(0x73);
    /// Open (Execute in the USB table).
    pub const OPEN: KeyCode = KeyCode(0x74);
    /// Help.
    pub const HELP: KeyCode = KeyCode(0x75);
    /// Select.
    pub const SELECT: KeyCode = KeyCode(0x77);
    /// Again (repeat the last action).
    pub const AGAIN: KeyCode = KeyCode(0x79);
    /// Undo.
    pub const UNDO: KeyCode = KeyCode(0x7A);
    /// Cut.
    pub const CUT: KeyCode = KeyCode(0x7B);
    /// Copy.
    pub const COPY: KeyCode = KeyCode(0x7C);
    /// Paste.
    pub const PASTE: KeyCode = KeyCode(0x7D);
    /// Find.
    pub const FIND: KeyCode = KeyCode(0x7E);
    /// Mute.
    pub const AUDIO_VOLUME_MUTE: KeyCode = KeyCode(0x7F);
    /// Volume up.
    pub const AUDIO_VOLUME_UP: KeyCode = KeyCode(0x80);
    /// Volume down.
    pub const AUDIO_VOLUME_DOWN: KeyCode = KeyCode(0x81);
    /// The keypad's comma (Brazilian keyboards).
    pub const NUMPAD_COMMA: KeyCode = KeyCode(0x85);
    /// The key left of the right Shift on a Japanese keyboard (ろ).
    pub const INTL_RO: KeyCode = KeyCode(0x87);
    /// Katakana/Hiragana on a Japanese keyboard.
    pub const KANA_MODE: KeyCode = KeyCode(0x88);
    /// The ¥ key on a Japanese keyboard.
    pub const INTL_YEN: KeyCode = KeyCode(0x89);
    /// Henkan (convert) on a Japanese keyboard.
    pub const CONVERT: KeyCode = KeyCode(0x8A);
    /// Muhenkan (do not convert) on a Japanese keyboard.
    pub const NON_CONVERT: KeyCode = KeyCode(0x8B);
    /// Hangul/English on a Korean keyboard, Kana on an Apple Japanese one.
    pub const LANG_1: KeyCode = KeyCode(0x90);
    /// Hanja on a Korean keyboard, Eisu on an Apple Japanese one.
    pub const LANG_2: KeyCode = KeyCode(0x91);
    /// Katakana.
    pub const LANG_3: KeyCode = KeyCode(0x92);
    /// Hiragana.
    pub const LANG_4: KeyCode = KeyCode(0x93);
    /// Zenkaku/Hankaku on a Japanese keyboard.
    pub const LANG_5: KeyCode = KeyCode(0x94);
    /// The left Control key.
    pub const CONTROL_LEFT: KeyCode = KeyCode(0xE0);
    /// The left Shift key.
    pub const SHIFT_LEFT: KeyCode = KeyCode(0xE1);
    /// The left Alt key (Option on an Apple keyboard).
    pub const ALT_LEFT: KeyCode = KeyCode(0xE2);
    /// The left Meta key (Command on an Apple keyboard).
    pub const META_LEFT: KeyCode = KeyCode(0xE3);
    /// The right Control key.
    pub const CONTROL_RIGHT: KeyCode = KeyCode(0xE4);
    /// The right Shift key.
    pub const SHIFT_RIGHT: KeyCode = KeyCode(0xE5);
    /// The right Alt key (Option on an Apple keyboard, AltGr on many layouts).
    pub const ALT_RIGHT: KeyCode = KeyCode(0xE6);
    /// The right Meta key (Command on an Apple keyboard).
    pub const META_RIGHT: KeyCode = KeyCode(0xE7);
}
