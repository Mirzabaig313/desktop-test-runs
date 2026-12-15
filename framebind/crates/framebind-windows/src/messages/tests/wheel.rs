//! Wheel messages as scroll steps.

use framebind_core::{ScrollInput, ScrollInputPhase};

use super::super::ScreenPoint;
use super::super::wheel::*;
use super::{position, words};

const THREE_LINES: WheelSettings = WheelSettings {
    units: 3,
    page_px: 600.0,
    scale: 2.0,
};

/// The scroll of one wheel message of `delta` at (110, 220) on the screen, over a client area
/// whose corner is at (10, 20).
fn scroll(msg: u32, delta: i16, settings: WheelSettings) -> Option<ScrollInput> {
    let origin = ScreenPoint { x_px: 10, y_px: 20 };
    wheel(msg, words(0, delta.cast_unsigned()), position(110, 220))?.scroll(settings, origin, 99)
}

#[test]
fn a_notch_up_moves_the_content_down() {
    // Three lines of 16 dp at two pixels a dp.
    let expected = ScrollInput::new(100.0, 200.0, 0.0, 96.0, 99, ScrollInputPhase::Step);
    assert_eq!(scroll(WM_MOUSEWHEEL, 120, THREE_LINES), Some(expected));
}

#[test]
fn a_tilt_right_moves_the_content_left() {
    let expected = ScrollInput::new(100.0, 200.0, -96.0, 0.0, 99, ScrollInputPhase::Step);
    assert_eq!(scroll(WM_MOUSEHWHEEL, 120, THREE_LINES), Some(expected));
}

#[test]
fn a_small_delta_is_part_of_a_notch() {
    let step = scroll(WM_MOUSEWHEEL, -30, THREE_LINES).map(|input| input.dy_px);
    assert_eq!(step, Some(-24.0));
}

#[test]
fn a_notch_is_at_most_a_page() {
    for units in [WHEEL_PAGESCROLL, 1_000, WHEEL_PAGESCROLL - 1] {
        let settings = WheelSettings {
            units,
            ..THREE_LINES
        };
        let step = scroll(WM_MOUSEWHEEL, 120, settings).map(|input| input.dy_px);
        assert_eq!(step, Some(600.0));
    }
}

#[test]
fn a_wheel_that_moves_nothing_is_dropped() {
    assert_eq!(scroll(WM_MOUSEWHEEL, 0, THREE_LINES), None);
    let off = WheelSettings {
        units: 0,
        ..THREE_LINES
    };
    assert_eq!(scroll(WM_MOUSEWHEEL, 120, off), None);
}

#[test]
fn bad_wheel_settings_are_refused() {
    for scale in [0.0, -1.0, f32::NAN, f32::INFINITY, 17.0] {
        let settings = WheelSettings {
            scale,
            ..THREE_LINES
        };
        assert_eq!(scroll(WM_MOUSEWHEEL, 120, settings), None);
    }
    for page_px in [0.0, -600.0, f32::NAN, f32::INFINITY] {
        let settings = WheelSettings {
            page_px,
            ..THREE_LINES
        };
        assert_eq!(scroll(WM_MOUSEWHEEL, 120, settings), None);
    }
}

#[test]
fn another_message_is_no_wheel_message() {
    for msg in [0, WM_MOUSEWHEEL - 1, WM_MOUSEWHEEL + 1, u32::MAX] {
        assert!(wheel(msg, words(0, 120), 0).is_none());
    }
}
