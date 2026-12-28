//! Decoders for the window's messages. Any process of the session can post one, so no value is
//! trusted: a decoder follows no pointer and returns `None` for a value Windows never sends.
//!
//! The Win32 constants are repeated here because the decoders build on every target and the
//! bindings on Windows only.

pub(crate) mod buttons;
pub(crate) mod character;
pub(crate) mod cursor;
pub(crate) mod key;
pub(crate) mod pointer;
pub(crate) mod wheel;
pub(crate) mod window;

#[cfg(test)]
mod tests;

/// A position on the screen in physical pixels. It is negative on a monitor to the left of the
/// primary one or above it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScreenPoint {
    pub(crate) x_px: i32,
    pub(crate) y_px: i32,
}

impl ScreenPoint {
    /// x is the low word and y the high word, both signed.
    fn from_lparam(lparam: isize) -> ScreenPoint {
        let words = lparam.cast_unsigned();
        ScreenPoint {
            x_px: i32::from(low_word(words).cast_signed()),
            y_px: i32::from(high_word(words).cast_signed()),
        }
    }

    /// Relative to the client area, whose corner is at `origin` on the screen.
    pub(crate) fn in_client(self, origin: ScreenPoint) -> (f32, f32) {
        (
            self.x_px.saturating_sub(origin.x_px) as f32,
            self.y_px.saturating_sub(origin.y_px) as f32,
        )
    }
}

/// `LOWORD`.
fn low_word(value: usize) -> u16 {
    (value & 0xFFFF) as u16
}

/// `HIWORD`.
fn high_word(value: usize) -> u16 {
    (value >> 16 & 0xFFFF) as u16
}
