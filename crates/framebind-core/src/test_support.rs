//! Helpers shared by the crate's tests.

use framebind_layout::{Dimension, LayoutStyle, Offsets, Position};
use framebind_text::{Font, TextPainter};

use crate::Modifiers;

const FONT: &[u8] = include_bytes!("../../framebind-text/tests/fixtures/MPLUS1p-Latin.ttf");

/// Draws with a Latin subset of M+ 1p.
pub(crate) fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

pub(crate) const NO_KEYS: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};

pub(crate) const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NO_KEYS
};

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

pub(crate) const BOMB_MESSAGE: &str = "the payload's drop panics";

/// A panic payload whose drop panics too, with `inner` as the payload if there is one and `message`
/// otherwise.
pub(crate) struct Bomb {
    inner: Option<Box<Bomb>>,
    message: &'static str,
}

impl Drop for Bomb {
    fn drop(&mut self) {
        match self.inner.take() {
            Some(inner) => std::panic::panic_any(*inner),
            // The payload type of `panic!` with a literal.
            None => std::panic::panic_any(self.message),
        }
    }
}

impl Bomb {
    /// Panics with [`BOMB_MESSAGE`] when dropped.
    pub(crate) fn new() -> Bomb {
        Bomb::saying(BOMB_MESSAGE)
    }

    pub(crate) fn saying(message: &'static str) -> Bomb {
        Bomb {
            inner: None,
            message,
        }
    }

    /// Its drop panics with another bomb as the payload.
    pub(crate) fn nested() -> Bomb {
        Bomb {
            inner: Some(Box::new(Bomb::new())),
            message: BOMB_MESSAGE,
        }
    }
}
