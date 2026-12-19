//! The strict reply decoder: the cap, the name's and the type's limits, the size field, malformed
//! replies, and that a reply's bytes are moved into the `PickedFile` or wiped, never copied or
//! freed unwiped.

use framebind_test::free_spy::watch;
use zeroize::Zeroizing;

use super::{delivered, fields, reply_sized, reply_with};
use crate::{
    MAX_FILE_NAME_BYTES, MAX_PICKED_FILE_BYTES, MAX_TYPE_BYTES, PickError, PickedFile, wire,
};

/// The marker text of the wipe tests, in a file's name, type and bytes; a `'static` literal, so
/// the test holds no heap copy of it. Lower case and a token, so it is a valid subtype.
const MARKER: &str = "framebind-file-picker-secret";

/// The type that carries the marker.
const MARKED_TYPE: &str = "application/framebind-file-picker-secret";

/// `reply` delivered on the channel and decoded under the production cap.
fn decode(reply: Vec<u8>) -> Result<Option<PickedFile>, PickError> {
    wire::decode_reply(delivered(reply), MAX_PICKED_FILE_BYTES)
}

/// `reply` decoded straight from its bytes under `cap`, as the fuzz entry does.
fn decode_capped(reply: Vec<u8>, cap: usize) -> Result<Option<PickedFile>, PickError> {
    wire::decode_bytes(Zeroizing::new(reply), cap)
}

/// What a decoded reply holds, for comparisons: `None` for a closed picker.
fn decoded(reply: Vec<u8>) -> Result<Option<(String, String, Vec<u8>)>, PickError> {
    decode(reply).map(|file| file.as_ref().map(fields))
}

/// A file of `len` bytes of `a`, with a size field that matches.
fn file_of(len: usize) -> Vec<u8> {
    reply_with("big.bin", "application/octet-stream", &vec![b'a'; len])
}

#[test]
fn a_reply_over_the_cap_is_refused() {
    let at_cap = decode(file_of(MAX_PICKED_FILE_BYTES)).expect("a file at the cap");
    assert_eq!(
        at_cap.map(|file| file.bytes().len()),
        Some(MAX_PICKED_FILE_BYTES)
    );
    let over = decode(file_of(MAX_PICKED_FILE_BYTES + 1)).map(|file| file.is_some());
    assert_eq!(over, Err(PickError::TooLarge));
    // The cap is the decoder's argument: a small cap refuses a small file the same way.
    let small = decode_capped(file_of(5), 4).map(|file| file.is_some());
    assert_eq!(small, Err(PickError::TooLarge));
    assert!(decode_capped(file_of(4), 4).is_ok_and(|file| file.is_some()));
}

#[test]
fn a_name_past_its_limit_is_refused() {
    let at_limit = "n".repeat(MAX_FILE_NAME_BYTES);
    let name = decoded(reply_with(&at_limit, "text/plain", b"x"))
        .expect("a name at its limit")
        .expect("a file")
        .0;
    assert_eq!(name.len(), MAX_FILE_NAME_BYTES);
    let past = "n".repeat(MAX_FILE_NAME_BYTES + 1);
    let result = decoded(reply_with(&past, "text/plain", b"x"));
    assert_eq!(result, Err(PickError::Unreadable));
    // The limit counts bytes, not characters: 512 two-byte characters fit, one more does not.
    let wide = "é".repeat(MAX_FILE_NAME_BYTES / 2);
    assert!(decoded(reply_with(&wide, "text/plain", b"x")).is_ok());
    let wider = format!("{wide}a");
    assert_eq!(
        decoded(reply_with(&wider, "text/plain", b"x")),
        Err(PickError::Unreadable)
    );
}

#[test]
fn a_type_outside_the_grammar_is_refused() {
    let at_limit = format!("application/{}", "t".repeat(MAX_TYPE_BYTES - 12));
    assert!(decoded(reply_with("a", &at_limit, b"x")).is_ok());
    let past = format!("{at_limit}t");
    for file_type in [
        past.as_str(),
        "",
        "text",
        "text/",
        "/plain",
        "Text/plain",
        "text/plain ",
        "text/plain;charset=utf-8",
        "*/*",
        "image/*",
        "text//plain",
    ] {
        let result = decoded(reply_with("a", file_type, b"x"));
        assert_eq!(result, Err(PickError::Unreadable), "{file_type:?}");
    }
}

#[test]
fn a_size_field_that_disagrees_is_refused() {
    let data = b"%PDF";
    for size in [0, 3, 5] {
        let reply = reply_sized(b"a.pdf", "application/pdf", size, data);
        assert_eq!(decoded(reply), Err(PickError::Unreadable), "size {size}");
    }
    let reply = reply_sized(b"a.pdf", "application/pdf", 4, data);
    assert!(decoded(reply).is_ok());
    // A size field over the cap is refused as too large before the bytes are read.
    let reply = reply_sized(b"a.pdf", "application/pdf", u32::MAX, data);
    assert_eq!(decoded(reply), Err(PickError::TooLarge));
}

#[test]
fn a_malformed_reply_is_refused() {
    let good = reply_with("a.txt", "text/plain", b"hello");
    let truncated = good[..good.len() - 1].to_vec();
    let mut trailing = good.clone();
    trailing.push(0);
    let bad_utf8 = reply_sized(b"\xffa.txt", "text/plain", 5, b"hello");
    let mut version_2 = good.clone();
    version_2[0] = 2;
    let mut result_2 = good.clone();
    result_2[1] = 2;
    let cases = [
        ("empty", Vec::new()),
        ("version only", vec![1]),
        ("truncated", truncated),
        ("trailing byte", trailing),
        ("name not UTF-8", bad_utf8),
        ("version 2", version_2),
        ("result 2", result_2),
        ("closed with a byte after", vec![1, 0, 0]),
    ];
    for (what, reply) in cases {
        assert_eq!(decoded(reply), Err(PickError::Unreadable), "{what}");
    }
    assert_eq!(
        decoded(good).map(|f| f.map(|f| f.2)),
        Ok(Some(b"hello".to_vec()))
    );
}

#[test]
fn an_empty_file_and_an_empty_name_decode() {
    let file = decoded(reply_with("", "application/octet-stream", b""))
        .expect("a reply")
        .expect("a file");
    assert_eq!(
        file,
        (
            String::new(),
            "application/octet-stream".to_owned(),
            Vec::new()
        )
    );
}

#[test]
fn the_bytes_move_without_a_copy() {
    let mut reply = Vec::with_capacity(256);
    reply.extend_from_slice(&reply_with("a.txt", "text/plain", b"the bytes"));
    let (address, capacity) = (reply.as_ptr(), reply.capacity());
    let file = decode(reply).expect("a reply").expect("a file");
    assert_eq!(file.bytes(), b"the bytes");
    assert_eq!(file.bytes().as_ptr(), address);
    let bytes = file.into_bytes();
    assert_eq!(bytes.as_ptr(), address, "the reply's own buffer");
    assert_eq!(bytes.capacity(), capacity, "neither shrunk nor grown");
}

#[test]
fn the_moved_bytes_leave_no_name_behind() {
    // The name and the type sit before the bytes; the move must not leave them in the tail.
    let file = decode(reply_with(MARKER, MARKED_TYPE, b"ok"))
        .expect("a reply")
        .expect("a file");
    let mut bytes = file.into_bytes();
    let unwiped: Vec<u8> = std::mem::take(&mut *bytes);
    assert_eq!(unwiped, b"ok");
    let ((), freed) = watch(MARKER, || drop(unwiped));
    assert_eq!(freed, 0, "the tail past the bytes is zero");
}

#[test]
fn a_dropped_file_is_wiped() {
    let file = decode(reply_with(MARKER, MARKED_TYPE, MARKER.as_bytes()))
        .expect("a reply")
        .expect("a file");
    let ((), freed) = watch(MARKER, || drop(file));
    assert_eq!(freed, 0, "the name, the type and the bytes are wiped");
    // What `into_bytes` hands out still wipes itself, and so does what it leaves.
    let file = decode(reply_with(MARKER, MARKED_TYPE, MARKER.as_bytes()))
        .expect("a reply")
        .expect("a file");
    let (bytes, freed) = watch(MARKER, || file.into_bytes());
    assert_eq!(freed, 0, "the name and the type are wiped");
    let ((), freed) = watch(MARKER, || drop(bytes));
    assert_eq!(freed, 0, "the bytes are wiped");
    // The spy sees a block freed holding the marker: an unwiped copy is counted.
    let copy = MARKER.as_bytes().to_vec();
    let ((), freed) = watch(MARKER, || drop(copy));
    assert_eq!(freed, 1, "an unwiped block is counted");
}

#[test]
fn a_refused_reply_is_wiped() {
    let long_name = format!("{MARKER}{}", "n".repeat(MAX_FILE_NAME_BYTES));
    let mut early = reply_with(MARKER, MARKED_TYPE, MARKER.as_bytes());
    early[0] = 2;
    let mut trailing = reply_with(MARKER, MARKED_TYPE, MARKER.as_bytes());
    trailing.push(0);
    let cases = [
        ("refused at the version", early),
        (
            "a name past its limit",
            reply_with(&long_name, "text/plain", MARKER.as_bytes()),
        ),
        (
            "a type outside the grammar",
            reply_with(MARKER, "Text/plain", MARKER.as_bytes()),
        ),
        (
            "a size field that disagrees",
            reply_sized(MARKER.as_bytes(), MARKED_TYPE, 1, MARKER.as_bytes()),
        ),
        ("a trailing byte", trailing),
    ];
    for (what, reply) in cases {
        let payload = delivered(reply);
        let (result, freed) = watch(MARKER, || {
            wire::decode_reply(payload, MAX_PICKED_FILE_BYTES).map(|file| file.is_some())
        });
        assert_eq!(result, Err(PickError::Unreadable), "{what}");
        assert_eq!(freed, 0, "{what}: no block is freed holding the reply");
    }
    let over_cap = reply_with(MARKER, MARKED_TYPE, MARKER.as_bytes());
    let (result, freed) = watch(MARKER, || {
        wire::decode_bytes(Zeroizing::new(over_cap), MARKER.len() - 1).map(|file| file.is_some())
    });
    assert_eq!(result, Err(PickError::TooLarge));
    assert_eq!(freed, 0, "a file over the cap is wiped");
}
