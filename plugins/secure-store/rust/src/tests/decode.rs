//! The replies as a call reads them: one outside the layout is `Unavailable`, and never "no
//! secret".

use framebind_core::plugin::CancelToken;

use super::{answering, get_bytes, store_with, wait_for};
use crate::{MAX_SECRET_BYTES, SecureStore, SecureStoreError};

/// What each call that answers with a value makes of `reply`.
fn values(reply: &[u8]) -> [Result<(), SecureStoreError>; 3] {
    let (_app, _native, store) = store_with(answering(reply.to_vec()));
    wait_for(&store, |store: &SecureStore| {
        let cancel = CancelToken::new();
        [
            store.get("a", &cancel).map(drop),
            store.delete("a", &cancel).map(drop),
            store.security(&cancel).map(drop),
        ]
    })
}

/// What each call that answers with nothing makes of `reply`.
fn empties(reply: &[u8]) -> [Result<(), SecureStoreError>; 3] {
    let (_app, _native, store) = store_with(answering(reply.to_vec()));
    wait_for(&store, |store: &SecureStore| {
        let cancel = CancelToken::new();
        [
            store.put("a", b"b", &cancel),
            store.clear(&cancel),
            store.unlock(&cancel),
        ]
    })
}

const REFUSED: Result<(), SecureStoreError> = Err(SecureStoreError::Unavailable);

#[test]
fn another_version_is_unavailable_and_never_none() {
    // As version 1, the first says "no secret" and "was not there".
    for version in [0, 2, 255] {
        assert_eq!(values(&[version, 0])[..2], [REFUSED; 2]);
        assert_eq!(values(&[version, 1, 1])[2], REFUSED);
        assert_eq!(empties(&[version]), [REFUSED; 3]);
    }
}

#[test]
fn a_truncated_reply_is_unavailable() {
    assert_eq!(values(&[]), [REFUSED; 3]);
    assert_eq!(values(&[1]), [REFUSED; 3]);
    assert_eq!(empties(&[]), [REFUSED; 3]);
    let (_app, _native, store) = store_with(answering(vec![1, 1, 2, 0, 0, 0, b'x']));
    assert_eq!(get_bytes(&store, "a"), Err(SecureStoreError::Unavailable));
}

#[test]
fn trailing_reply_bytes_are_unavailable() {
    assert_eq!(values(&[1, 0, 0])[..2], [REFUSED; 2]);
    assert_eq!(values(&[1, 1, 1, 0])[2], REFUSED);
    assert_eq!(empties(&[1, 0]), [REFUSED; 3]);
}

#[test]
fn a_returned_secret_past_the_cap_is_refused() {
    for len in [0, MAX_SECRET_BYTES + 1] {
        let reply = super::found_reply(&vec![b'x'; len]);
        let (_app, _native, store) = store_with(answering(reply));
        let got = get_bytes(&store, "a");
        assert_eq!(got, Err(SecureStoreError::Unavailable), "{len} bytes");
    }
}

#[test]
fn an_unknown_security_value_is_unavailable() {
    for reply in [[1, 0, 1], [1, 3, 1], [1, 1, 0], [1, 1, 9]] {
        assert_eq!(values(&reply)[2], REFUSED, "{reply:?}");
    }
}
