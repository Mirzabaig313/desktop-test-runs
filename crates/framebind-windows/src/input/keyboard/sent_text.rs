//! Text a program types for the user, as a password manager does: `SendInput` with
//! `KEYEVENTF_UNICODE` sends one key message of `VK_PACKET` for each UTF-16 unit, and
//! `TranslateMessage` makes its character message
//! (<https://learn.microsoft.com/windows/win32/api/winuser/ns-winuser-keybdinput>). It reaches a
//! password field whole, whatever the user still holds, and is wiped.

use framebind_core::Modifiers;
use framebind_test::free_spy::watch;

use super::super::testing::*;
use crate::messages::character::{WM_CHAR, half_wipes};
use crate::messages::key::{WM_KEYDOWN, WM_KEYUP};

/// `VK_PACKET`, with the scan code 0.
const PACKET: (u16, u8) = (0xE7, 0);
const TAB: (u16, u8) = (0x09, 0x0F);

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };

/// A password no other test holds, with letters past ASCII and one past U+FFFF, which comes as
/// two units.
const PASSWORD: &str = "sentpasswordWN-\u{e4}\u{20ac}\u{1f600}-7";

/// Sends `text` as Windows hands it on, unit by unit, with `mods` held.
fn send(window: &mut Window, text: &str, mods: Modifiers) {
    for unit in text.encode_utf16() {
        let down = window.key(WM_KEYDOWN, PACKET, mods);
        assert!(!down.taken, "Windows makes the character of it");
        let typed = window.character(WM_CHAR, unit, mods);
        assert!(typed.is_some_and(|answer| answer.taken));
        assert!(!window.key(WM_KEYUP, PACKET, mods).taken);
    }
}

#[test]
fn sent_text_reaches_a_password_whole() {
    let mut window = password_window();
    send(&mut window, PASSWORD, NONE);
    assert_eq!(window.text(), PASSWORD);
}

#[test]
fn sent_text_is_wiped() {
    let mut window = password_window();
    let halves = half_wipes();
    let ((), frees) = watch(PASSWORD, || {
        send(&mut window, PASSWORD, NONE);
        drop(window);
    });
    assert_eq!(frees, 0, "no block was freed holding the password");
    assert_eq!(half_wipes() - halves, 1, "the pair's first half");
}

#[test]
fn a_held_ctrl_makes_no_shortcut_of_sent_text() {
    // The user still holds the keys that told the password manager to type. An `a` with Ctrl
    // would select what is there, and a `v` would paste over it.
    let mut window = password_window();
    send(&mut window, "java", CTRL);
    assert_eq!(window.text(), "java");
}

#[test]
fn a_tab_between_does_not_stop_sent_text() {
    let mut window = password_window();
    let _ = window.key(WM_KEYDOWN, TAB, NONE);
    // The Tab's own character is dropped with it.
    window.character(WM_CHAR, 0x09, NONE);
    window.focus_field();
    send(&mut window, "ab", NONE);
    assert_eq!(window.text(), "ab", "with no release of the Tab before it");
}
