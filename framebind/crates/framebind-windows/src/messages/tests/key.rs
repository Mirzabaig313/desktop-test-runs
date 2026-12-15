//! Key messages.

use super::super::key::*;

/// The `lparam` bits of a key: its scan code, the extended bit, whether it was down before.
fn bits(scan_code: u8, extended: bool, was_down: bool) -> isize {
    1 | isize::from(scan_code) << 16 | isize::from(extended) << 24 | isize::from(was_down) << 30
}

#[test]
fn a_key_message_decodes_its_fields() {
    assert!(
        key(WM_KEYDOWN, 0x25, bits(0x4B, true, false))
            == Some(KeyMessage {
                virtual_key: 0x25,
                scan_code: 0x4B,
                extended: true,
                repeat: false,
                released: false,
                system: false,
            })
    );
}

#[test]
fn a_held_key_repeats() {
    let repeat = |was_down| key(WM_KEYDOWN, 0x41, bits(0, false, was_down)).map(|k| k.repeat);
    assert_eq!(repeat(false), Some(false));
    assert_eq!(repeat(true), Some(true));
    // A release always was down before: that is no repeat.
    let up = key(WM_KEYUP, 0x41, bits(0, false, true)).map(|k| k.repeat);
    assert_eq!(up, Some(false));
}

#[test]
fn the_message_tells_release_and_system() {
    let kind = |msg| key(msg, 0x41, 1).map(|k| (k.released, k.system));
    assert_eq!(kind(WM_KEYDOWN), Some((false, false)));
    assert_eq!(kind(WM_KEYUP), Some((true, false)));
    assert_eq!(kind(WM_SYSKEYDOWN), Some((false, true)));
    assert_eq!(kind(WM_SYSKEYUP), Some((true, true)));
}

#[test]
fn a_virtual_key_out_of_range_is_refused() {
    for virtual_key in [0, 0xFF, 0x100, 0x1_0041, usize::MAX] {
        assert!(key(WM_KEYDOWN, virtual_key, 1).is_none());
    }
    assert!(key(WM_KEYDOWN, 0xFE, 1).is_some());
}

#[test]
fn another_message_is_no_key_message() {
    for msg in [0, WM_KEYDOWN - 1, WM_KEYUP + 1, WM_SYSKEYUP + 1, u32::MAX] {
        assert!(key(msg, 0x41, 1).is_none());
    }
}

#[test]
fn a_key_message_prints_no_key() {
    // 0x51 is Q and 0x10 its place on the keyboard: either says what was typed.
    let message = key(WM_KEYDOWN, 0x51, bits(0x10, false, false)).expect("a key");
    let shown = format!("{message:?}");
    assert_eq!(
        shown,
        "KeyMessage { repeat: false, released: false, system: false, .. }"
    );
}
