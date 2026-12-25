//! The decoders of the window's messages: each takes the numbers of one message as the window
//! procedure gets them (`msg`, `wparam`, `lparam`) and gives what it says, or `None` for another
//! message and for a value Windows never sends. Any process of the user's session can post a
//! message to the window, so every value is hostile input (guideline 38). No decoder follows a
//! pointer, calls Windows or makes a heap operation.
//!
//! The Win32 constants are written out here, each under its Win32 name, because the
//! decoders build on every target and the Windows bindings on Windows alone.

pub(crate) mod buttons;
pub(crate) mod character;
pub(crate) mod cursor;
pub(crate) mod key;
pub(crate) mod pointer;
pub(crate) mod wheel;
pub(crate) mod window;

#[cfg(test)]
mod tests;

/// A position on the screen in physical pixels, as pointer and wheel messages carry it. A
/// monitor left of or above the primary one has negative positions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScreenPoint {
    pub(crate) x_px: i32,
    pub(crate) y_px: i32,
}

impl ScreenPoint {
    /// The position an `lparam` carries: x in its low word and y in its high word, each signed
    /// (`GET_X_LPARAM`, `GET_Y_LPARAM`).
    fn from_lparam(lparam: isize) -> ScreenPoint {
        let words = lparam.cast_unsigned();
        ScreenPoint {
            x_px: i32::from(low_word(words).cast_signed()),
            y_px: i32::from(high_word(words).cast_signed()),
        }
    }

    /// The position in pixels from the top left of the client area, whose corner is at `origin`
    /// on the screen (`ClientToScreen` of (0, 0)). Always finite.
    pub(crate) fn in_client(self, origin: ScreenPoint) -> (f32, f32) {
        (
            self.x_px.saturating_sub(origin.x_px) as f32,
            self.y_px.saturating_sub(origin.y_px) as f32,
        )
    }
}

/// Bits 0 to 15 (`LOWORD`).
fn low_word(value: usize) -> u16 {
    (value & 0xFFFF) as u16
}

/// Bits 16 to 31 (`HIWORD`).
fn high_word(value: usize) -> u16 {
    (value >> 16 & 0xFFFF) as u16
}
