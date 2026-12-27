//! Test doubles shared by the crate's tests.

use framebind_layout::{Dimension, LayoutStyle, Offsets, Position};
use framebind_text::{Font, TextPainter};

use crate::Modifiers;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");

/// A text painter over the Latin subset of M+ 1p that `framebind-text` keeps for tests, so this
/// helper adds no use of the font outside this repository; text in other scripts needs a full font.
pub(crate) fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// No modifier keys held.
pub(crate) const NO_KEYS: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

/// An absolutely placed box at (`x`, `y`) dp, `w` by `h` dp.
pub(crate) fn placed(x: f32, y: f32, w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

/// What a plain [`Bomb`]'s drop panics with.
pub(crate) const BOMB_MESSAGE: &str = "the payload's drop panics";

/// A value whose own drop panics: as a panic payload, it tests that a payload is dropped
/// inside a second `catch_unwind`. Its drop panics with `inner` as the payload when given, or
/// else with its `message`.
pub(crate) struct Bomb {
    inner: Option<Box<Bomb>>,
    message: &'static str,
}

impl Drop for Bomb {
    fn drop(&mut self) {
        match self.inner.take() {
            Some(inner) => std::panic::panic_any(*inner),
            // A `&'static str` payload, as `panic!` with a literal gives.
            None => std::panic::panic_any(self.message),
        }
    }
}

impl Bomb {
    /// A bomb whose drop panics with [`BOMB_MESSAGE`].
    pub(crate) fn new() -> Bomb {
        Bomb::saying(BOMB_MESSAGE)
    }

    /// A bomb whose drop panics with `message`, to tell it from other bombs.
    pub(crate) fn saying(message: &'static str) -> Bomb {
        Bomb {
            inner: None,
            message,
        }
    }

    /// A bomb whose drop panics with a plain [`Bomb`] as the payload, whose own drop panics
    /// again.
    pub(crate) fn nested() -> Bomb {
        Bomb {
            inner: Some(Box::new(Bomb::new())),
            message: BOMB_MESSAGE,
        }
    }
}
