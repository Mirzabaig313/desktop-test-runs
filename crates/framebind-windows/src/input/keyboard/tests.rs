//! Key and character messages through the driver to an app with a field.

use framebind_core::Modifiers;

use super::super::testing::*;

const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_CHAR: u32 = 0x0102;
const WM_SYSCHAR: u32 = 0x0106;

/// Virtual keys and their scan codes on a US keyboard.
const BACKSPACE: (u16, u8) = (0x08, 0x0E);
const ESCAPE: (u16, u8) = (0x1B, 0x01);
const F4: (u16, u8) = (0x73, 0x3E);
const F5: (u16, u8) = (0x74, 0x3F);
const LETTER_Q: (u16, u8) = (0x51, 0x10);

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const ALT_GR: Modifiers = Modifiers {
    ctrl: true,
    alt: true,
    ..NONE
};

#[test]
fn typing_reaches_the_focused_field() {
    let mut window = window();
    window.focus_field();
    let typed = window.character(WM_CHAR, u16::from(b'x'), NONE);
    assert!(typed.is_some_and(|answer| answer.taken));
    assert_eq!(window.text(), "x");
    assert!(window.key(WM_KEYDOWN, BACKSPACE, NONE).taken);
    assert_eq!(window.text(), "");
}

#[test]
fn a_key_carries_its_place_on_the_keyboard() {
    let mut window = window();
    window.focus_target();
    assert!(window.key(WM_KEYDOWN, F5, NONE).taken);
    // F5 is usage 0x3E on the keyboard page.
    assert_eq!(window.seen(), ["f5 at 0x3e"]);
}

#[test]
fn alt_f4_is_passed_on() {
    let mut window = window();
    let answer = window.key(WM_SYSKEYDOWN, F4, ALT);
    assert!(!answer.taken, "Windows closes the window");
}

#[test]
fn escape_goes_back_once_no_field_has_the_focus() {
    let mut window = window();
    window.focus_field();
    assert!(!window.key(WM_KEYDOWN, ESCAPE, NONE).taken);
    assert!(window.seen().is_empty());
    window.focus_target();
    assert!(window.key(WM_KEYDOWN, ESCAPE, NONE).taken);
    assert_eq!(window.seen(), ["back"]);
    // Windows also makes a character of the press.
    let character = window.character(WM_CHAR, 0x1B, NONE);
    assert!(character.is_some_and(|answer| answer.taken));
}

#[test]
fn a_release_is_passed_on() {
    let mut window = window();
    assert!(!window.key(WM_KEYUP, F5, NONE).taken);
    assert!(window.seen().is_empty());
}

#[test]
fn an_alt_character_in_a_field_goes_to_windows() {
    let mut window = window();
    window.focus_field();
    assert!(!window.key(WM_SYSKEYDOWN, LETTER_Q, ALT).taken);
    let alt_q = window.character(WM_SYSCHAR, u16::from(b'q'), ALT);
    assert!(
        alt_q.is_some_and(|answer| !answer.taken),
        "no shortcut takes it"
    );
    let alt_space = window.character(WM_SYSCHAR, u16::from(b' '), ALT);
    assert!(
        alt_space.is_some_and(|answer| !answer.taken),
        "the window menu's"
    );
    assert_eq!(window.text(), "", "nothing typed");
}

#[test]
fn an_alt_shortcut_works_in_a_field() {
    let mut window = window();
    window.focus_field();
    let alt_a = window.character(WM_SYSCHAR, u16::from(b'a'), ALT);
    assert!(alt_a.is_some_and(|answer| answer.taken));
    assert_eq!(window.seen(), ["shortcut"]);
    assert_eq!(window.text(), "");
}

#[test]
fn an_alt_gr_character_is_text() {
    let mut window = window();
    window.focus_field();
    let at_sign = window.character(WM_CHAR, u16::from(b'@'), ALT_GR);
    assert!(at_sign.is_some_and(|answer| answer.taken));
    assert_eq!(window.text(), "@");
}

#[test]
fn a_dead_key_message_goes_to_windows() {
    const WM_DEADCHAR: u32 = 0x0103;
    let mut window = window();
    window.focus_field();
    assert_eq!(window.character(WM_DEADCHAR, 0x60, NONE), None);
}

#[test]
fn a_closed_window_passes_keys_on() {
    let mut window = window();
    window.fixture.driver.close();
    assert!(!window.key(WM_KEYDOWN, F5, NONE).taken);
    assert_eq!(window.character(WM_CHAR, u16::from(b'x'), NONE), None);
    assert!(window.seen().is_empty());
}
