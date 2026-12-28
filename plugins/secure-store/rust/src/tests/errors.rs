use framebind_core::plugin::{HALF_FAILED_CODE, PluginError};

use crate::SecureStoreError;
use crate::platform::{CLEAR, DELETE, ErrorCode, GET, PUT, SECURITY, UNLOCK};

fn code(code: i32) -> PluginError {
    PluginError::Plugin {
        code,
        message: "a text of the system with a secret".to_owned(),
    }
}

#[test]
fn each_error_code_maps_to_its_error() {
    let expected = [
        SecureStoreError::BadName,
        SecureStoreError::Empty,
        SecureStoreError::TooLarge,
        SecureStoreError::Full,
        SecureStoreError::KeyLost,
        SecureStoreError::Corrupt,
        SecureStoreError::Unavailable,
        SecureStoreError::Io,
        SecureStoreError::NotSigned,
        SecureStoreError::TooWeak,
        SecureStoreError::NoHardware,
        SecureStoreError::Locked,
        SecureStoreError::Refused,
        SecureStoreError::UnknownVersion,
        SecureStoreError::Busy,
        SecureStoreError::TimedOut,
        SecureStoreError::Cancelled,
    ];
    for (number, error) in (1..).zip(expected) {
        assert_eq!(SecureStoreError::from_plugin(GET, code(number)), error);
        assert_eq!(
            ErrorCode::from_number(number).map(ErrorCode::code),
            Some(number)
        );
    }
}

#[test]
fn an_unknown_error_code_is_unavailable() {
    for number in [i32::MIN, HALF_FAILED_CODE, 0, 18, 257, i32::MAX] {
        let error = SecureStoreError::from_plugin(GET, code(number));
        assert_eq!(error, SecureStoreError::Unavailable, "code {number}");
    }
}

#[test]
fn the_channels_own_errors_map_by_name() {
    for (answer, error) in [
        (PluginError::TooLarge, SecureStoreError::TooLarge),
        (PluginError::Busy, SecureStoreError::Busy),
        (PluginError::Cancelled, SecureStoreError::Cancelled),
        (PluginError::TimedOut, SecureStoreError::TimedOut),
        (PluginError::HostGone, SecureStoreError::Closed),
        (PluginError::Missing, SecureStoreError::Unavailable),
        (PluginError::UnknownMethod, SecureStoreError::Unavailable),
        (PluginError::BadMessage, SecureStoreError::Unavailable),
    ] {
        assert_eq!(SecureStoreError::from_plugin(PUT, answer), error);
    }
}

#[test]
fn a_message_too_large_is_a_puts_alone() {
    for method in [GET, DELETE, CLEAR, SECURITY, UNLOCK] {
        let error = SecureStoreError::from_plugin(method, PluginError::TooLarge);
        assert_eq!(error, SecureStoreError::Unavailable, "method {method}");
    }
}

#[test]
fn an_error_never_shows_the_halfs_text() {
    for number in 0..19 {
        let error = SecureStoreError::from_plugin(GET, code(number));
        for shown in [error.to_string(), format!("{error:?}")] {
            assert!(!shown.contains("text of the system"), "{shown}");
        }
        assert!(std::error::Error::source(&error).is_none());
    }
}

#[test]
fn a_failed_put_says_whether_it_may_have_stored() {
    use SecureStoreError as E;
    let either = [E::Unavailable, E::Io, E::TimedOut, E::Cancelled, E::Closed];
    for error in either {
        assert!(error.may_have_stored(), "{error:?}");
    }
    let not_stored = [
        E::BadName,
        E::Empty,
        E::TooLarge,
        E::Full,
        E::KeyLost,
        E::Corrupt,
        E::NotSigned,
        E::TooWeak,
        E::NoHardware,
        E::Locked,
        E::Refused,
        E::UnknownVersion,
        E::Busy,
    ];
    for error in not_stored {
        assert!(!error.may_have_stored(), "{error:?}");
    }
}
