//! The pure parts of the text store, the COM object the Text Services Framework reads and edits
//! the focused field through (desktop spec §8.1): [`lock`] is its lock bookkeeping, and
//! [`composition`] turns its calls into [`ImeEdit`](framebind_core::ImeEdit)s. Offsets are
//! UTF-16 units on both sides.
//!
//! A text service runs inside this process, and its offsets, counts and texts are checked like
//! any other input from outside: a call out of range is refused with a [`StoreError`] and
//! changes nothing. A secret field has no text service at all, so no password passes here; the
//! types print no text, offset or length all the same, since they do not know their field.

use std::fmt;

pub(crate) mod composition;
pub(crate) mod lock;

#[cfg(test)]
mod tests;

/// The result codes the store answers with, under their Win32 names.
pub(crate) const S_OK: i32 = 0;
pub(crate) const E_INVALIDARG: i32 = 0x8007_0057_u32.cast_signed();
const TS_E_INVALIDPOS: i32 = 0x8004_0200_u32.cast_signed();
const TS_E_NOLOCK: i32 = 0x8004_0201_u32.cast_signed();
const TS_E_NOLAYOUT: i32 = 0x8004_0206_u32.cast_signed();
const TS_E_SYNCHRONOUS: i32 = 0x8004_0208_u32.cast_signed();
const TS_E_READONLY: i32 = 0x8004_0209_u32.cast_signed();
const TS_S_ASYNC: i32 = 0x0004_0300;

/// Why the store refuses a call. Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreError {
    /// The call needs a lock the text service does not hold.
    NoLock,
    /// The call changes the text of a field that only shows it.
    ReadOnly,
    /// An offset is negative, past the text, or the range is reversed.
    BadPosition,
    /// A flag, a count or an enum value the interface does not name, or a text that is too long
    /// or not valid UTF-16.
    BadArgument,
    /// The field has no place on the screen yet: no frame laid it out, or no field is served.
    NoLayout,
}

impl StoreError {
    /// The `HRESULT` the store's method returns.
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

/// A range of the field's text, checked: `start` is at most `end`, and `end` at most the text's
/// length.
///
/// Its `Debug` prints no offset.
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
    /// The range from `start` to `end` in a text of `len` units (a store call's `acpStart` and
    /// `acpEnd`).
    pub(crate) fn checked(start: i32, end: i32, len: usize) -> Result<TextRange, StoreError> {
        match (usize::try_from(start), usize::try_from(end)) {
            (Ok(start), Ok(end)) if start <= end && end <= len => Ok(TextRange { start, end }),
            _ => Err(StoreError::BadPosition),
        }
    }

    /// The range of `count` units from `start` in a text of `len` units
    /// (`ITfRangeACP::GetExtent`'s answer).
    pub(crate) fn from_extent(start: i32, count: i32, len: usize) -> Result<TextRange, StoreError> {
        let end = start.checked_add(count).ok_or(StoreError::BadPosition)?;
        TextRange::checked(start, end, len)
    }
}

/// The focused field as the shell reads it right before a call of the store.
///
/// Its `Debug` prints no length.
#[derive(Clone, Copy)]
pub(crate) struct FieldState {
    /// The text's length (`App::ime_selection`).
    pub(crate) len: usize,
    /// The field takes no edit (`InputConfig::read_only`).
    pub(crate) read_only: bool,
}

impl fmt::Debug for FieldState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FieldState")
            .field("read_only", &self.read_only)
            .finish_non_exhaustive()
    }
}

/// What a call of the text service changed (`TS_TEXTCHANGE`): the units from `start` to
/// `old_end` are now those from `start` to `new_end`.
///
/// Its `Debug` prints no offset.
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
    /// Where the new text is: `InsertTextAtSelection`'s answer.
    pub(crate) fn inserted(self) -> TextRange {
        TextRange {
            start: self.start,
            end: self.new_end,
        }
    }
}
