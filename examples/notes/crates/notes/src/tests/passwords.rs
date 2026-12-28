use framebind_core::plugin::Zeroizing;
use framebind_plugin_secure_store::{Secret, SecureStoreError};

use crate::passwords::{Action, MAX_PASSWORD_BYTES, password_in, refusal, typed_bytes};

fn secret(bytes: &[u8]) -> Secret {
    Secret::new(Zeroizing::new(bytes.to_vec()))
}

/// What is saved can be read back, and the rest is refused on both ways.
#[test]
fn one_rule_decides_what_a_password_is() {
    let longest = "x".repeat(MAX_PASSWORD_BYTES);
    for text in ["pässword", " ", &longest] {
        let bytes = typed_bytes(text).expect("a password");
        assert_eq!(password_in(&Secret::new(bytes)), Some(text));
    }
    let too_long = "x".repeat(MAX_PASSWORD_BYTES + 1);
    for text in ["", "a\tb", "two\nlines", "\x1b[2J", &too_long] {
        assert!(typed_bytes(text).is_none());
        assert_eq!(password_in(&secret(text.as_bytes())), None);
    }
    assert_eq!(password_in(&secret(b"\xff\xfe")), None);
}

#[test]
fn a_refusal_says_what_did_not_happen_and_why() {
    assert_eq!(
        refusal(Action::Save, SecureStoreError::TooWeak),
        "The password was not saved. On this system other programs that you run could read and \
         change it."
    );
    let unsigned = refusal(Action::Save, SecureStoreError::NotSigned);
    assert!(unsigned.contains("not signed"), "{unsigned}");
    // After these the store's docs say that either password can be there.
    for error in [
        SecureStoreError::Io,
        SecureStoreError::TimedOut,
        SecureStoreError::Unavailable,
        SecureStoreError::Cancelled,
        SecureStoreError::Closed,
    ] {
        let words = refusal(Action::Save, error);
        assert!(words.contains("may not have been saved"), "{words}");
    }
}
