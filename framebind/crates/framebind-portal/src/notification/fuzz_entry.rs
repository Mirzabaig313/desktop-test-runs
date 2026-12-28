//! What the `portal_answer` fuzz target runs: the readers of the notification portal's answers.

use super::call::Failure;
use super::read_version;
use crate::connection::NO_REPLY;
use crate::fuzz_entry::{ERROR, ERROR_NAME, Input, METHOD_RETURN};

/// Reads `bytes` as an answer of the portal: the name of an error behind a first byte of 0, else the
/// answer to the question for the version, in the form that the byte chooses.
///
/// Only the bus's error for a program that left says that a post may have been carried out. A version
/// is a `u32` in a variant and nothing else.
pub fn portal_answer(bytes: &[u8]) {
    const SIGNATURES: [&str; 5] = ["", "v", "u", "vv", "a{sv}"];
    let Some(input) = Input::new(bytes, &SIGNATURES) else {
        return;
    };
    if input.shape == 0 {
        let Ok(name) = std::str::from_utf8(input.body) else {
            return;
        };
        let without_body = Input::new(&bytes[..1], &SIGNATURES).expect("one byte");
        if let Some(message) = without_body.message(ERROR, &[(ERROR_NAME, name)]) {
            let failure = Failure::of(&message.into());
            assert_ne!(failure, Failure::Disconnected);
            assert_eq!(failure == Failure::PortalLeft, name == NO_REPLY);
        }
        return;
    }
    let Some(message) = input.message(METHOD_RETURN, &[]) else {
        return;
    };
    if let Some(version) = read_version(&message) {
        assert_eq!(input.shape, 1);
        assert_eq!(input.body[..2], [1, b'u']);
        assert_eq!(input.number_at(4), Some(version));
    }
}
