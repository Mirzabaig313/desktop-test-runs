//! The character messages, `WM_CHAR` and `WM_SYSCHAR`. They carry UTF-16 units, so a character past
//! U+FFFF comes in two. It may belong to a password: no type here prints one, and a kept first half
//! is wiped.

use std::fmt;

use framebind_core::image::Zeroizing;

use super::key::was_down;

pub(crate) const WM_CHAR: u32 = 0x0102;
pub(crate) const WM_DEADCHAR: u32 = 0x0103;
pub(crate) const WM_SYSCHAR: u32 = 0x0106;
pub(crate) const WM_SYSDEADCHAR: u32 = 0x0107;

/// `Debug` prints no character.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CharacterStep {
    Typed {
        character: char,
        /// The key is held and repeats.
        repeat: bool,
        /// Typed with Alt: a shortcut or the window menu's key, not text.
        system: bool,
    },
    /// The first half of a pair, kept until the second comes.
    Waiting,
    /// A half without its partner, a control character, whose key comes in a key message, or no
    /// UTF-16 unit.
    Refused,
}

impl fmt::Debug for CharacterStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CharacterStep::Typed { .. } => f.debug_struct("Typed").finish_non_exhaustive(),
            CharacterStep::Waiting => f.write_str("Waiting"),
            CharacterStep::Refused => f.write_str("Refused"),
        }
    }
}

/// Joins surrogate pairs. Keeps at most the first half of one, and wipes it when it is used,
/// replaced or dropped. `Debug` does not say whether there is one.
pub(crate) struct Characters {
    high: Zeroizing<Option<u16>>,
}

impl fmt::Debug for Characters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Characters").finish_non_exhaustive()
    }
}

impl Characters {
    pub(crate) fn new() -> Characters {
        Characters {
            high: Zeroizing::new(None),
        }
    }

    /// `None` for a message that carries no character. It leaves a kept half alone, since
    /// `SendInput` puts a key message between the two halves.
    ///
    /// A first half without a second half is dropped.
    pub(crate) fn take(&mut self, msg: u32, wparam: usize, lparam: isize) -> Option<CharacterStep> {
        let system = match msg {
            WM_CHAR => false,
            WM_SYSCHAR => true,
            _ => return None,
        };
        let high = self.take_high();
        let Ok(unit) = u16::try_from(wparam) else {
            return Some(CharacterStep::Refused);
        };
        if matches!(unit, 0xD800..=0xDBFF) {
            *self.high = Some(unit);
            return Some(CharacterStep::Waiting);
        }
        let character = match (high, unit) {
            (Some(high), 0xDC00..=0xDFFF) => char::decode_utf16([high, unit]).next(),
            _ => char::decode_utf16([unit]).next(),
        };
        Some(match character {
            Some(Ok(character)) if !character.is_control() => CharacterStep::Typed {
                character,
                repeat: was_down(lparam),
                system,
            },
            _ => CharacterStep::Refused,
        })
    }

    /// Drops a kept half whose partner will not come or must not join it.
    pub(crate) fn forget(&mut self) {
        self.take_high();
    }

    /// Takes the kept half and wipes it here.
    fn take_high(&mut self) -> Option<u16> {
        let high = *self.high;
        if high.is_some() {
            // `Zeroizing` wipes the old value as it drops.
            self.high = Zeroizing::new(None);
            #[cfg(test)]
            HALF_WIPES.set(HALF_WIPES.get() + 1);
        }
        high
    }

    #[cfg(test)]
    pub(super) fn kept_half(&self) -> &Zeroizing<Option<u16>> {
        &self.high
    }
}

#[cfg(test)]
thread_local! {
    /// How many kept halves were wiped on this thread.
    static HALF_WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn half_wipes() -> usize {
    HALF_WIPES.get()
}
