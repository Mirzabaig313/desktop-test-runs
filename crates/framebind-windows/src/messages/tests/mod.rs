//! The decoders of the window's messages: each with the numbers Windows sends, and with the
//! numbers it never sends.

use framebind_host::testing::heap;

use super::character::{CharacterStep, Characters, WM_CHAR, WM_SYSCHAR};
use super::key::{WM_KEYDOWN, key};
use super::pointer::{PointerInput, PointerTable, WM_POINTERDOWN, WM_POINTERUP, pointer};
use super::wheel::{WM_MOUSEWHEEL, WheelSettings, wheel};
use super::window::{WM_DPICHANGED, WM_SIZE, dpi_change, size};
use super::*;
use crate::background::Background;
use crate::clipboard::{Clipboard, WM_DESTROYCLIPBOARD};
use crate::keys::route::{KeyRoute, KeyStep};
use crate::keys::{base_character, modifiers};

mod buttons;
mod character;
mod cursor;
mod key;
mod pointer;
mod wheel;
mod window;

/// A `wparam` of a low and a high word.
fn words(low: u16, high: u16) -> usize {
    usize::from(low) | usize::from(high) << 16
}

/// The `lparam` of a screen position.
fn position(x: i16, y: i16) -> isize {
    words(x.cast_unsigned(), y.cast_unsigned()).cast_signed()
}

#[test]
fn a_client_position_subtracts_the_origin() {
    let at = ScreenPoint {
        x_px: -100,
        y_px: 40,
    };
    let origin = ScreenPoint {
        x_px: -300,
        y_px: 10,
    };
    assert_eq!(at.in_client(origin), (200.0, 30.0));
    let far = ScreenPoint {
        x_px: i32::MIN,
        y_px: i32::MAX,
    };
    let (x, y) = far.in_client(ScreenPoint {
        x_px: i32::MAX,
        y_px: i32::MIN,
    });
    assert!(x.is_finite() && y.is_finite(), "no overflow");
}

#[test]
fn decoding_a_message_allocates_nothing() {
    let mut pointers = PointerTable::new();
    let mut characters = Characters::new();
    let input = PointerInput {
        pointer_type: 4,
        x_px: 1.0,
        y_px: 2.0,
        client_px: (800.0, 600.0),
        time_ns: 3,
    };
    let settings = WheelSettings {
        units: 3,
        page_px: 600.0,
        scale: 1.0,
    };
    let mut route = KeyRoute::new();
    let control = modifiers([0, i16::MIN, 0, 0, 0]);
    let mut background = Background::new();
    let mut clipboard = Clipboard::new(1);
    let mut decoded = 0;
    let _serial = heap::exclusive();
    let ops = heap::ops_here(|| {
        for msg in [WM_POINTERDOWN, WM_POINTERUP] {
            if let Some(message) = pointer(msg, words(1, 0x16), position(5, 6)) {
                let _ = std::hint::black_box(pointers.route(message, input));
                decoded += 1;
            }
        }
        let scrolled = wheel(WM_MOUSEWHEEL, words(0, 120), position(5, 6))
            .and_then(|message| message.scroll(settings, ScreenPoint::default(), 7));
        decoded += i32::from(scrolled.is_some());
        decoded += i32::from(key(WM_KEYDOWN, 0x08, 1).is_some());
        for unit in [0x61, 0xD83D, 0xDE00, 0xDC00] {
            let step = characters.take(WM_CHAR, unit, 1);
            decoded += i32::from(matches!(step, Some(CharacterStep::Typed { .. })));
        }
        decoded += i32::from(size(WM_SIZE, 0, position(800, 600)).is_some());
        let moved = dpi_change(WM_DPICHANGED, words(144, 144), [0, 0, 1200, 900]);
        decoded += i32::from(moved.is_some());
        if let Some(pressed) = key(WM_KEYDOWN, 0xBC, 1) {
            let step = route.step(pressed, control, base_character(0x2C), false);
            decoded += i32::from(matches!(step, KeyStep::App(_)));
        }
        route.clear();
        let typed = route.character(WM_SYSCHAR, 0x71, 1, control);
        decoded += i32::from(matches!(typed, Some(KeyStep::App(_))));
        decoded += i32::from(background.message(WM_SIZE, 1, 0).is_some());
        decoded += i32::from(clipboard.message(WM_DESTROYCLIPBOARD, 0).is_some());
    });
    assert_eq!(decoded, 12, "every decoder took its message");
    assert_eq!(ops, 0);
}
