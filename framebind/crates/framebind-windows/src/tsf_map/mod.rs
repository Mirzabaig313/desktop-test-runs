//! The parts of the text store that need no Windows: its lock ([`lock`]) and its edits
//! ([`composition`]). Offsets are UTF-16 units.
//!
//! A text service is not trusted: a call out of range gets a [`StoreError`] and changes nothing.
//! The types print no text, offset or length, since those can be private.

use std::fmt;

pub(crate) mod composition;
pub(crate) mod lock;

#[cfg(test)]
mod tests;

/// The store's results, under their Win32 names.
pub(crate) const S_OK: i32 = 0;
pub(crate) const E_INVALIDARG: i32 = 0x8007_0057_u32.cast_signed();
const TS_E_INVALIDPOS: i32 = 0x8004_0200_u32.cast_signed();
const TS_E_NOLOCK: i32 = 0x8004_0201_u32.cast_signed();
const TS_E_NOLAYOUT: i32 = 0x8004_0206_u32.cast_signed();
const TS_E_SYNCHRONOUS: i32 = 0x8004_0208_u32.cast_signed();
const TS_E_READONLY: i32 = 0x8004_0209_u32.cast_signed();
const TS_S_ASYNC: i32 = 0x0004_0300;

/// Why the store refuses a call, which then changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreError {
    /// The text service does not hold the lock it needs.
    NoLock,
    ReadOnly,
    /// An offset is negative or past the text, or the range is reversed.
    BadPosition,
    /// An unknown flag or enum value, a wrong count, or a text that is too long or not valid
    /// UTF-16.
    BadArgument,
    /// No field is served, or no frame has laid it out yet.
    NoLayout,
}

impl StoreError {
    pub(crate) fn result_code(self) -> i32 {
        match self {
            StoreError::NoLock => TS_E_NOLOCK,
            StoreError::ReadOnly => TS_E_READONLY,
            StoreError::BadPosition => TS_E_INVALIDPOS,
            StoreError::BadArgument => E_INVALIDARG,
            StoreError::NoLayout => TS_E_NOLAYOUT,
        }
    }
}

/// A checked range: `start` is at most `end`, and `end` at most the text's length. `Debug` prints
/// no offset.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextRange {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl fmt::Debug for TextRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextRange").finish_non_exhaustive()
    }
}

impl TextRange {
    /// Checks a store call's `acpStart` and `acpEnd`.
    pub(crate) fn checked(start: i32, end: i32, len: usize) -> Result<TextRange, StoreError> {
        match (usize::try_from(start), usize::try_from(end)) {
            (Ok(start), Ok(end)) if start <= end && end <= len => Ok(TextRange { start, end }),
            _ => Err(StoreError::BadPosition),
        }
    }

    /// Checks a start and a length, as `ITfRangeACP::GetExtent` gives them.
    pub(crate) fn from_extent(start: i32, count: i32, len: usize) -> Result<TextRange, StoreError> {
        let end = start.checked_add(count).ok_or(StoreError::BadPosition)?;
        TextRange::checked(start, end, len)
    }
}

/// The focused field right before a call of the store. `Debug` prints no length.
#[derive(Clone, Copy)]
pub(crate) struct FieldState {
    pub(crate) len: usize,
    pub(crate) read_only: bool,
}

impl fmt::Debug for FieldState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FieldState")
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

/// `TS_TEXTCHANGE`: the units from `start` to `old_end` became those from `start` to `new_end`.
/// `Debug` prints no offset.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextChange {
    pub(crate) start: usize,
    pub(crate) old_end: usize,
    pub(crate) new_end: usize,
}

impl fmt::Debug for TextChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextChange").finish_non_exhaustive()
    }
}

impl TextChange {
    /// Where the new text is.
    pub(crate) fn inserted(self) -> TextRange {
        TextRange {
            start: self.start,
            end: self.new_end,
        }
    }
}
