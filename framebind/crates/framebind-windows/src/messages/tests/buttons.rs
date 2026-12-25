//! A mouse's other buttons from a pointer message's flags, and what changed between two messages.

use framebind_core::PointerButton;

use super::super::buttons::OtherButtons;
use super::super::pointer::{WM_POINTERUPDATE, pointer};
use super::{position, words};

const SECOND_BUTTON: u16 = 0x0020;
const THIRD_BUTTON: u16 = 0x0040;
const FOURTH_BUTTON: u16 = 0x0080;
const FIFTH_BUTTON: u16 = 0x0100;
const FIRST_BUTTON: u16 = 0x0010;

fn buttons(flags: u16) -> OtherButtons {
    let message = pointer(WM_POINTERUPDATE, words(1, flags), position(0, 0));
    message.expect("a pointer message").other_buttons
}

fn changes(from: u16, to: u16) -> Vec<(PointerButton, bool)> {
    buttons(from).changes(buttons(to)).collect()
}

#[test]
fn the_first_button_is_not_another() {
    assert!(buttons(FIRST_BUTTON).is_empty());
    assert_eq!(buttons(FIRST_BUTTON), OtherButtons::NONE);
}

#[test]
fn each_flag_is_its_button() {
    let pairs = [
        (SECOND_BUTTON, PointerButton::Secondary),
        (THIRD_BUTTON, PointerButton::Middle),
        (FOURTH_BUTTON, PointerButton::Back),
        (FIFTH_BUTTON, PointerButton::Forward),
    ];
    for (flag, button) in pairs {
        assert_eq!(changes(0, flag), [(button, true)]);
        assert_eq!(changes(flag, 0), [(button, false)]);
    }
}

#[test]
fn releases_come_before_presses() {
    let seen = changes(SECOND_BUTTON | FIRST_BUTTON, THIRD_BUTTON);
    assert_eq!(
        seen,
        [
            (PointerButton::Secondary, false),
            (PointerButton::Middle, true)
        ]
    );
}

#[test]
fn unchanged_buttons_change_nothing() {
    let held = SECOND_BUTTON | FOURTH_BUTTON;
    assert!(changes(held, held | FIRST_BUTTON).is_empty());
}

#[test]
fn bits_past_the_fifth_button_are_ignored() {
    // Bit 9 and up are other flags (`PRIMARY`, `CONFIDENCE`, `CANCELED`), not buttons.
    assert!(buttons(0xFE00).is_empty());
}
