//! A keyboard layout and a compose table for the tests, over the traits the decoder reads them
//! through: part of a US layout with a dead acute accent on the apostrophe's key.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::Modifiers;

use super::keys::{
    ALT_L, BACKSPACE, CONTROL_L, DEAD_ACUTE, DEAD_CIRCUMFLEX, DELETE, F1, INSERT, ISO_LEFT_TAB,
    ISO_LEVEL3_SHIFT, KP_0, KP_INSERT, MULTI_KEY, RETURN, RIGHT, SHIFT_L, TAB,
};
use super::{ComposeKeys, Fed, KeyLayout, ModifierMasks, PressedKey};

/// Evdev codes of the fake layout's keys.
pub(crate) const CODE_1: u32 = 2;
pub(crate) const CODE_BACKSPACE: u32 = 14;
pub(crate) const CODE_TAB: u32 = 15;
pub(crate) const CODE_E: u32 = 18;
pub(crate) const CODE_ENTER: u32 = 28;
pub(crate) const CODE_CONTROL: u32 = 29;
pub(crate) const CODE_A: u32 = 30;
pub(crate) const CODE_ACUTE: u32 = 40;
pub(crate) const CODE_CIRCUMFLEX: u32 = 41;
pub(crate) const CODE_SHIFT: u32 = 42;
pub(crate) const CODE_X: u32 = 45;
pub(crate) const CODE_C: u32 = 46;
pub(crate) const CODE_V: u32 = 47;
pub(crate) const CODE_ALT: u32 = 56;
pub(crate) const CODE_SPACE: u32 = 57;
pub(crate) const CODE_F5: u32 = 63;
pub(crate) const CODE_F10: u32 = 68;
pub(crate) const CODE_KP_0: u32 = 82;
pub(crate) const CODE_ALT_GR: u32 = 100;
pub(crate) const CODE_RIGHT: u32 = 106;
pub(crate) const CODE_INSERT: u32 = 110;
pub(crate) const CODE_DELETE: u32 = 111;
pub(crate) const CODE_MULTI: u32 = 127;

/// The masks of the fake layout, as `wl_keyboard.modifiers` carries them.
pub(crate) const SHIFT: u32 = 1;
pub(crate) const CONTROL: u32 = 1 << 2;
pub(crate) const ALT: u32 = 1 << 3;
pub(crate) const NUM_LOCK: u32 = 1 << 4;
pub(crate) const LOGO: u32 = 1 << 6;
pub(crate) const LEVEL3: u32 = 1 << 7;

/// What a [`FakeLayout`] was told last.
pub(crate) type SharedMasks = Rc<Cell<ModifierMasks>>;

#[derive(Default)]
pub(crate) struct FakeLayout {
    pub(crate) masks: SharedMasks,
}

/// The keysym and the characters of `code`: what it types now, and with nothing held.
fn entry(code: u32, held: u32) -> Option<(u32, Option<char>, Option<char>)> {
    let shift = held & SHIFT != 0;
    let letter = |lower: char| {
        let typed = if shift {
            lower.to_ascii_uppercase()
        } else {
            lower
        };
        Some((u32::from(typed), Some(typed), Some(lower)))
    };
    let named = |symbol: u32| Some((symbol, None, None));
    match code {
        CODE_1 if shift => Some((u32::from('!'), Some('!'), Some('1'))),
        CODE_1 => letter('1'),
        // libxkbcommon gives these keys their control characters.
        CODE_BACKSPACE => Some((BACKSPACE, Some('\u{8}'), Some('\u{8}'))),
        CODE_ENTER => Some((RETURN, Some('\r'), Some('\r'))),
        CODE_TAB if shift => named(ISO_LEFT_TAB),
        CODE_TAB => Some((TAB, Some('\t'), Some('\t'))),
        CODE_E if held & LEVEL3 != 0 => Some((0x20AC, Some('€'), Some('e'))),
        CODE_E => letter('e'),
        CODE_A => letter('a'),
        CODE_X => letter('x'),
        CODE_C => letter('c'),
        CODE_V => letter('v'),
        CODE_SPACE => letter(' '),
        CODE_ACUTE => named(DEAD_ACUTE),
        CODE_CIRCUMFLEX => named(DEAD_CIRCUMFLEX),
        CODE_MULTI => named(MULTI_KEY),
        CODE_SHIFT => named(SHIFT_L),
        CODE_CONTROL => named(CONTROL_L),
        CODE_ALT => named(ALT_L),
        CODE_ALT_GR => named(ISO_LEVEL3_SHIFT),
        CODE_F5 => named(F1 + 4),
        CODE_F10 => named(F1 + 9),
        CODE_RIGHT => named(RIGHT),
        CODE_INSERT => named(INSERT),
        CODE_DELETE => Some((DELETE, Some('\u{7F}'), Some('\u{7F}'))),
        // The pc keypad: Num Lock gives the digit, and Shift takes Num Lock back.
        CODE_KP_0 if (held & NUM_LOCK != 0) != shift => Some((KP_0, Some('0'), None)),
        CODE_KP_0 => named(KP_INSERT),
        _ => None,
    }
}

impl KeyLayout for FakeLayout {
    fn set_modifiers(&mut self, masks: ModifierMasks) {
        self.masks.set(masks);
    }

    fn modifiers(&self) -> Modifiers {
        let held = self.masks.get().depressed;
        Modifiers {
            shift: held & SHIFT != 0,
            ctrl: held & CONTROL != 0,
            alt: held & ALT != 0,
            meta: held & LOGO != 0,
        }
    }

    fn key(&self, code: u32) -> Option<PressedKey> {
        let held = self.masks.get().depressed;
        let (symbol, character, base) = entry(code, held)?;
        let unshifted = entry(code, held & !SHIFT).map(|(symbol, ..)| symbol);
        Some(PressedKey {
            symbol,
            character,
            base,
            repeats: !matches!(code, CODE_SHIFT | CODE_CONTROL | CODE_ALT | CODE_ALT_GR),
            latin: true,
            shift_used: held & SHIFT != 0 && unshifted != Some(symbol),
        })
    }
}

/// The sequences of the fake table and what each makes. [`FakeTable::custom`] takes the place of
/// an empty one.
const SEQUENCES: [(&[u32], &str); 6] = [
    (&[DEAD_ACUTE, 'e' as u32], "é"),
    (&[DEAD_ACUTE, ' ' as u32], "'"),
    (&[DEAD_ACUTE, DEAD_ACUTE], "´"),
    (&[DEAD_CIRCUMFLEX, 'e' as u32], "ê"),
    (&[MULTI_KEY, 'a' as u32, 'e' as u32], "æ"),
    (&[MULTI_KEY, 'x' as u32], ""),
];

/// What a [`FakeCompose`] keeps.
#[derive(Default)]
pub(crate) struct FakeTable {
    /// The keysyms since the sequence began: what libxkbcommon keeps as a position.
    pub(crate) sequence: Vec<u32>,
    composed: Option<Vec<u8>>,
    /// What Multi_key and `x` make.
    pub(crate) custom: Vec<u8>,
}

/// A compose table with the rules of `xkb_compose_state_feed`.
#[derive(Default)]
pub(crate) struct FakeCompose(pub(crate) Rc<RefCell<FakeTable>>);

impl ComposeKeys for FakeCompose {
    fn feed(&mut self, symbol: u32) -> Fed {
        if matches!(symbol, SHIFT_L | CONTROL_L | ALT_L | ISO_LEVEL3_SHIFT) {
            return Fed::Ignored;
        }
        let table = &mut *self.0.borrow_mut();
        if table.composed.take().is_some() {
            table.sequence.clear();
        }
        let waited = !table.sequence.is_empty();
        table.sequence.push(symbol);
        if let Some((_, text)) = SEQUENCES.iter().find(|(keys, _)| *keys == table.sequence) {
            table.composed = Some(if text.is_empty() {
                table.custom.clone()
            } else {
                text.as_bytes().to_vec()
            });
            return Fed::Composed;
        }
        if SEQUENCES
            .iter()
            .any(|(keys, _)| keys.starts_with(&table.sequence))
        {
            return Fed::Waiting;
        }
        table.sequence.clear();
        if waited { Fed::Cancelled } else { Fed::Nothing }
    }

    fn text(&self, into: &mut [u8]) -> usize {
        let table = self.0.borrow();
        let composed = table.composed.as_deref().unwrap_or_default();
        let room = into.len().min(composed.len());
        into[..room].copy_from_slice(&composed[..room]);
        composed.len()
    }

    fn reset(&mut self) {
        let mut table = self.0.borrow_mut();
        table.sequence.clear();
        table.composed = None;
    }
}
