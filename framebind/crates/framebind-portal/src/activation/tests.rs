//! One token, kept once and taken once, and which texts are none.

use super::{MAX_ACTIVATION_TOKEN_BYTES, Slot, keep_activation_token, take_activation_token};

#[test]
fn a_token_is_taken_once() {
    assert_eq!(take_activation_token(), None);
    assert!(keep_activation_token("first"));
    assert!(keep_activation_token("second"));
    assert_eq!(take_activation_token().as_deref(), Some("second"));
    assert_eq!(take_activation_token(), None);
}

#[test]
fn a_token_is_short_printable_ascii() {
    let slot = Slot::new();
    let longest = "t".repeat(MAX_ACTIVATION_TOKEN_BYTES);
    for token in ["a", "gnome-shell/App/12-3-host_TIME4 ~!", &longest] {
        assert!(slot.keep(token), "{token}");
        assert_eq!(slot.take().as_deref(), Some(token));
    }
    let too_long = format!("{longest}t");
    assert!(slot.keep("earlier"));
    for text in ["", "a\0", "a\nb", "a\x7f", "\u{e9}", &too_long] {
        assert!(!slot.keep(text), "{text:?}");
    }
    assert_eq!(slot.take().as_deref(), Some("earlier"), "nothing changed");
}
