//! The character messages (`WM_CHAR`, and `WM_SYSCHAR` for one typed with Alt): UTF-16 units,
//! where a character past U+FFFF comes as two messages, joined strictly. A character may belong
//! to a password, so no type here prints one and the kept half of a pair is wiped.

use std::fmt;

use framebind_core::image::Zeroizing;

use super::key::was_down;

pub(crate) const WM_CHAR: u32 = 0x0102;
pub(crate) const WM_DEADCHAR: u32 = 0x0103;
pub(crate) const WM_SYSCHAR: u32 = 0x0106;
pub(crate) const WM_SYSDEADCHAR: u32 = 0x0107;

/// What a character message did.
///
/// Its `Debug` prints no character.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CharacterStep {
    /// A whole character.
    Typed {
        character: char,
        /// The keyboard repeats a held key.
        repeat: bool,
        /// A system character: Alt is held, so it is a shortcut or the window menu's key and no
        /// text.
        system: bool,
    },
    /// The first half of a pair, kept until the second comes.
    Waiting,
    /// No character: a half with no partner, a control character (its key comes as a key
    /// message), or a number that is no UTF-16 unit.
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

/// Joins the units of the character messages. It keeps at most one unit, the first half of a
/// pair, which is wiped when it is used, replaced or dropped.
///
/// Its `Debug` prints nothing it keeps, not even whether it keeps something.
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

    /// Takes one message; `None` for any other than the two that carry a character, which leaves
    /// a kept half where it is: a program that types for the user (`SendInput`) sends a key
    /// message between the two halves.
    ///
    /// A first half followed by anything but a second half types nothing: it is dropped, and
    /// the unit after it stands for itself.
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

    /// Drops a kept half, whose partner is not coming or is not to join it. `KeyRoute` calls it
    /// whenever the focused field changes, since the pair would split over two fields, when the
    /// window loses the focus, and when a character is dropped with no [`Characters::take`].
    pub(crate) fn forget(&mut self) {
        self.take_high();
    }

    /// The kept half, if any, wiped here.
    fn take_high(&mut self) -> Option<u16> {
        let high = *self.high;
        if high.is_some() {
            // The old value wipes itself as it drops.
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
    /// How many kept halves [`Characters`] wiped on this thread.
    static HALF_WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn half_wipes() -> usize {
    HALF_WIPES.get()
}
