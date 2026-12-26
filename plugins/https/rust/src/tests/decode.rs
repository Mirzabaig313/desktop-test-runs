//! Checks the reply decoder against the reply and refused lines of
//! `plugins/https/wire-vectors.txt`, and that a reply's bytes are moved into the `Response` or
//! wiped, never copied or freed unwiped.

use framebind_test::free_spy::watch;

use super::vectors::{from_hex, lines};
use super::{delivered, reply_with};
use crate::{HttpsError, MAX_BODY_BYTES, Response, wire};

/// The prefix of a reply line's name.
pub(super) const REPLY_PREFIX: &str = "reply-";

/// The prefix of a refused reply line's name.
const REFUSED_PREFIX: &str = "refused-";

/// The end of the name of a line whose hex stops after the body's length.
const FILLED_SUFFIX: &str = "-filled";

/// The byte a filled line's body is made of.
const FILL: u8 = b'a';

/// The marker text of the wipe tests; a `'static` literal, so the test holds no heap copy of it.
const MARKER: &str = "framebind-https-reply-secret";

/// The request a reply answers: its kept names, in order, and its body cap.
pub(super) struct Asked {
    pub(super) kept: &'static [&'static str],
    pub(super) max_body_bytes: usize,
}

/// A request with no kept name, under the default configuration.
const NO_KEPT: Asked = Asked {
    kept: &[],
    max_body_bytes: MAX_BODY_BYTES,
};

/// A request that keeps `Retry-After` and `ETag`, under the default configuration.
const RETRY_AND_ETAG: Asked = Asked {
    kept: &["Retry-After", "ETag"],
    max_body_bytes: MAX_BODY_BYTES,
};

/// A request that keeps `ETag`, under the default configuration.
const ETAG: Asked = Asked {
    kept: &["ETag"],
    max_body_bytes: MAX_BODY_BYTES,
};

/// A request with no kept name, under the file's `limits` configuration.
const LIMITS: Asked = Asked {
    kept: &[],
    max_body_bytes: 1_024,
};

/// The request each reply or refused line's comment states.
pub(super) fn asked_by(name: &str) -> Option<&'static Asked> {
    Some(match name {
        "reply-ok-json" | "reply-status-100" | "reply-status-599" => &NO_KEPT,
        "reply-kept-headers" => &RETRY_AND_ETAG,
        "reply-kept-empty-value" | "reply-kept-value-at-cap" => &ETAG,
        "reply-body-at-cap-filled" => &LIMITS,
        "refused-version-0" | "refused-version-2" | "refused-version-only" => &NO_KEPT,
        "refused-status-0" | "refused-status-99" | "refused-status-600" => &NO_KEPT,
        "refused-status-max" | "refused-trailing-byte" | "refused-truncated" => &NO_KEPT,
        "refused-status-wraps-to-200" => &NO_KEPT,
        "refused-kept-entry-missing" | "refused-kept-count-short" => &RETRY_AND_ETAG,
        "refused-kept-count-long" => &ETAG,
        "refused-kept-entry-extra" | "refused-kept-value-over-cap" => &ETAG,
        "refused-kept-value-not-ascii" | "refused-kept-value-not-utf8" => &ETAG,
        "refused-kept-bad-option-tag" => &ETAG,
        "reply-kept-value-with-tab" | "refused-kept-value-cr" | "refused-kept-value-lf" => &ETAG,
        "refused-kept-value-nul" | "refused-kept-value-del" => &ETAG,
        "refused-body-over-cap-filled" => &LIMITS,
        _ => return None,
    })
}

/// What a reply line's comment says the reply holds.
pub(super) struct Expected {
    pub(super) status: u16,
    pub(super) headers: Vec<(&'static str, Option<String>)>,
    pub(super) body: Vec<u8>,
}

/// The reply each reply line's comment states.
pub(super) fn expected_by(name: &str) -> Option<Expected> {
    let empty = |status| Expected {
        status,
        headers: Vec::new(),
        body: Vec::new(),
    };
    Some(match name {
        "reply-ok-json" => Expected {
            body: b"{\"ok\":true}".to_vec(),
            ..empty(200)
        },
        "reply-kept-headers" => Expected {
            headers: vec![("Retry-After", Some("120".to_owned())), ("ETag", None)],
            ..empty(429)
        },
        "reply-kept-empty-value" => Expected {
            headers: vec![("ETag", Some(String::new()))],
            ..empty(304)
        },
        "reply-kept-value-at-cap" => Expected {
            headers: vec![("ETag", Some("a".repeat(1_024)))],
            ..empty(200)
        },
        "reply-kept-value-with-tab" => Expected {
            headers: vec![("ETag", Some("a\tb ~".to_owned()))],
            ..empty(200)
        },
        "reply-status-100" => empty(100),
        "reply-status-599" => empty(599),
        "reply-body-at-cap-filled" => Expected {
            body: vec![FILL; 1_024],
            ..empty(200)
        },
        _ => return None,
    })
}

/// The message of a line: its hex, and for a filled line as many `FILL` bytes as the body's
/// length, the hex's last four bytes, says.
fn message(name: &str, hex: &str) -> Vec<u8> {
    let mut bytes = from_hex(hex);
    if name.ends_with(FILLED_SUFFIX) {
        let length: [u8; 4] = bytes[bytes.len() - 4..]
            .try_into()
            .expect("four bytes, sliced above");
        let length = usize::try_from(u32::from_le_bytes(length)).expect("a u32 fits a usize");
        bytes.resize(bytes.len() + length, FILL);
    }
    bytes
}

/// The message of the line called `name`.
pub(super) fn vector(name: &str) -> Vec<u8> {
    let found: Vec<_> = lines().into_iter().filter(|(n, _)| *n == name).collect();
    assert_eq!(found.len(), 1, "one line is called {name}");
    message(name, found[0].1)
}

/// The kept names of `asked`, as the request holds them.
fn kept_names(asked: &Asked) -> Vec<String> {
    asked.kept.iter().map(|name| (*name).to_owned()).collect()
}

/// `reply` delivered on the channel and decoded as the reply to `asked`.
fn decode(reply: Vec<u8>, asked: &Asked) -> Result<Response, HttpsError> {
    let payload = delivered(reply);
    wire::decode_reply(payload, &kept_names(asked), asked.max_body_bytes)
}

/// Decodes the line called `name` as the reply to the request its comment states.
fn decode_vector(name: &str) -> Result<Response, HttpsError> {
    let asked = asked_by(name).unwrap_or_else(|| panic!("no request for {name}"));
    decode(vector(name), asked)
}

/// Asserts that each line of `names` is refused as `Malformed`.
fn assert_refused(names: &[&str]) {
    for name in names {
        assert!(name.starts_with(REFUSED_PREFIX), "{name}");
        let result = decode_vector(name).map(drop);
        assert_eq!(result, Err(HttpsError::Malformed), "{name}");
    }
}

#[test]
fn every_reply_vector_decodes_to_its_fields() {
    let replies: Vec<_> = lines()
        .into_iter()
        .filter(|(name, _)| name.starts_with(REPLY_PREFIX))
        .collect();
    assert!(!replies.is_empty());
    for (name, _) in replies {
        let expected = expected_by(name).unwrap_or_else(|| panic!("no reply for {name}"));
        let response = decode_vector(name).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(response.status(), expected.status, "{name}");
        for (header, value) in &expected.headers {
            assert_eq!(
                response.header(header),
                value.as_deref(),
                "{name}: {header}"
            );
        }
        assert_eq!(response.body(), expected.body.as_slice(), "{name}");
    }
}

#[test]
fn every_reply_line_is_named_by_a_test() {
    for (name, _) in lines() {
        if name.starts_with(REPLY_PREFIX) {
            assert!(expected_by(name).is_some(), "{name}");
        }
        if name.starts_with(REPLY_PREFIX) || name.starts_with(REFUSED_PREFIX) {
            assert!(asked_by(name).is_some(), "{name}");
        }
    }
    for name in [
        "reply-ok-json",
        "reply-kept-headers",
        "reply-kept-empty-value",
        "reply-kept-value-at-cap",
        "reply-status-100",
        "reply-status-599",
        "reply-body-at-cap-filled",
        "reply-kept-value-with-tab",
    ] {
        assert_eq!(
            lines().iter().filter(|(n, _)| *n == name).count(),
            1,
            "{name}"
        );
    }
}

#[test]
fn a_version_other_than_1_is_refused() {
    assert_refused(&["refused-version-0", "refused-version-2"]);
}

#[test]
fn a_status_outside_100_to_599_is_refused() {
    assert_refused(&[
        "refused-status-0",
        "refused-status-99",
        "refused-status-600",
        "refused-status-max",
        "refused-status-wraps-to-200",
    ]);
}

#[test]
fn a_missing_or_extra_kept_entry_is_refused() {
    assert_refused(&[
        "refused-kept-entry-missing",
        "refused-kept-entry-extra",
        "refused-kept-count-short",
        "refused-kept-count-long",
    ]);
}

#[test]
fn a_kept_value_over_its_cap_is_refused() {
    assert_refused(&["refused-kept-value-over-cap"]);
}

#[test]
fn a_kept_value_not_ascii_is_refused() {
    assert_refused(&["refused-kept-value-not-ascii"]);
}

#[test]
fn a_kept_value_with_a_control_byte_is_refused() {
    assert_refused(&[
        "refused-kept-value-cr",
        "refused-kept-value-lf",
        "refused-kept-value-nul",
        "refused-kept-value-del",
    ]);
}

#[test]
fn a_kept_value_not_utf8_is_refused() {
    assert_refused(&["refused-kept-value-not-utf8"]);
}

#[test]
fn an_option_tag_other_than_0_or_1_is_refused() {
    assert_refused(&["refused-kept-bad-option-tag"]);
}

#[test]
fn a_body_over_the_cap_is_refused() {
    assert_refused(&["refused-body-over-cap-filled"]);
}

#[test]
fn a_byte_after_the_body_is_refused() {
    assert_refused(&["refused-trailing-byte"]);
}

#[test]
fn a_truncated_reply_is_refused() {
    assert_refused(&["refused-truncated", "refused-version-only"]);
}

#[test]
fn every_refused_line_is_named_by_a_test() {
    let tested = [
        "refused-version-0",
        "refused-version-2",
        "refused-status-0",
        "refused-status-99",
        "refused-status-600",
        "refused-status-max",
        "refused-status-wraps-to-200",
        "refused-kept-entry-missing",
        "refused-kept-entry-extra",
        "refused-kept-count-short",
        "refused-kept-count-long",
        "refused-kept-value-over-cap",
        "refused-kept-value-not-ascii",
        "refused-kept-value-not-utf8",
        "refused-kept-bad-option-tag",
        "refused-body-over-cap-filled",
        "refused-trailing-byte",
        "refused-truncated",
        "refused-version-only",
        "refused-kept-value-cr",
        "refused-kept-value-lf",
        "refused-kept-value-nul",
        "refused-kept-value-del",
    ];
    let in_file: Vec<&str> = lines()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with(REFUSED_PREFIX))
        .collect();
    assert_eq!(in_file, tested);
}

#[test]
fn header_names_match_in_any_case() {
    let response = decode_vector("reply-kept-headers").expect("a reply line");
    assert_eq!(response.header("retry-after"), Some("120"));
    assert_eq!(response.header("RETRY-AFTER"), Some("120"));
    assert_eq!(response.header("etag"), None, "kept but not sent");
    assert_eq!(response.header("Date"), None, "not kept");
}

#[test]
fn debug_of_a_response_shows_no_secret() {
    let reply = reply_with(&[Some("secret-tag")], b"secret-body");
    let response = decode(reply, &ETAG).expect("a valid reply");
    let shown = format!("{response:?}");
    assert!(shown.contains("status: 200"), "{shown}");
    assert!(shown.contains("kept: 1"), "{shown}");
    assert!(shown.contains("body_len: 11"), "{shown}");
    assert!(!shown.contains("secret"), "{shown}");
    assert!(!shown.contains("ETag"), "{shown}");
}

#[test]
fn the_body_moves_without_a_copy() {
    let mut reply = Vec::with_capacity(256);
    reply.extend_from_slice(&reply_with(&[Some("tag")], b"the body"));
    let (address, capacity) = (reply.as_ptr(), reply.capacity());
    let response = decode(reply, &ETAG).expect("a valid reply");
    assert_eq!(response.body(), b"the body");
    assert_eq!(response.body().as_ptr(), address);
    let body = response.into_body();
    assert_eq!(body.as_ptr(), address, "the reply's own buffer");
    assert_eq!(body.capacity(), capacity, "neither shrunk nor grown");
    assert_eq!(body.as_slice(), b"the body");
}

#[test]
fn a_refused_reply_is_wiped() {
    let over_cap = "a".repeat(1_025);
    // Refused at the start (the version); and after the marker value was copied out: at a
    // second value over its cap, at the body over the request's cap, at a trailing byte.
    let mut early = reply_with(&[Some(MARKER)], MARKER.as_bytes());
    early[0] = 2;
    let value_over_cap = reply_with(&[Some(MARKER), Some(&over_cap)], MARKER.as_bytes());
    let body_over_cap = reply_with(&[Some(MARKER)], MARKER.as_bytes());
    let mut trailing = reply_with(&[Some(MARKER)], MARKER.as_bytes());
    trailing.push(0);
    let cases = [
        (early, &ETAG, MAX_BODY_BYTES),
        (value_over_cap, &RETRY_AND_ETAG, MAX_BODY_BYTES),
        (body_over_cap, &ETAG, MARKER.len() - 1),
        (trailing, &ETAG, MAX_BODY_BYTES),
    ];
    for (i, (reply, asked, max_body_bytes)) in cases.into_iter().enumerate() {
        let payload = delivered(reply);
        let kept = kept_names(asked);
        let (result, freed) = watch(MARKER, || {
            wire::decode_reply(payload, &kept, max_body_bytes).map(drop)
        });
        assert_eq!(result, Err(HttpsError::Malformed), "case {i}");
        assert_eq!(freed, 0, "case {i}: no block is freed holding the reply");
    }
}

#[test]
fn a_dropped_response_is_wiped() {
    let response =
        decode(reply_with(&[Some(MARKER)], MARKER.as_bytes()), &ETAG).expect("a valid reply");
    let ((), freed) = watch(MARKER, || drop(response));
    assert_eq!(freed, 0, "the kept value and the body are wiped");
}

#[test]
fn the_moved_body_leaves_no_header_behind() {
    // The kept value sits before the body; the move must not leave it in the buffer's tail.
    let response = decode(reply_with(&[Some(MARKER)], b"ok"), &ETAG).expect("a valid reply");
    let mut body = response.into_body();
    let unwiped: Vec<u8> = std::mem::take(&mut *body);
    assert_eq!(unwiped, b"ok");
    let ((), freed) = watch(MARKER, || drop(unwiped));
    assert_eq!(freed, 0, "the tail past the body is zero");
}
