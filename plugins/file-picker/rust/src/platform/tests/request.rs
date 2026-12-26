//! The request reader: every request line of the vectors, and messages that do not decode.

use framebind_core::plugin::{PluginError, Writer};

use super::answered;
use crate::platform::ErrorCode;
use crate::platform::request::decode_request;
use crate::tests::vectors::{bytes, types_of, vectors};

#[test]
fn every_valid_request_line_decodes() {
    let (valid, _) = vectors();
    let requests: Vec<_> = valid.iter().filter(|v| v.name == "pick").collect();
    assert_eq!(requests.len(), 6, "every request line is read");
    for v in requests {
        let payload = bytes(v.hex);
        let types = decode_request(&payload).unwrap_or_else(|e| panic!("{e:?}: {}", v.line));
        assert_eq!(types, types_of(v.fields), "{}", v.line);
    }
}

#[test]
fn every_refused_request_line_is_code_three() {
    let (_, invalid) = vectors();
    let refused: Vec<_> = invalid.iter().filter(|v| v.name == "pick").collect();
    assert_eq!(refused.len(), 13, "every refused request line is read");
    for v in refused {
        let result = decode_request(&bytes(v.hex)).map(|types| types.len());
        assert_eq!(result, Err(answered(ErrorCode::BadType)), "{}", v.line);
    }
}

#[test]
fn a_type_outside_utf8_is_code_three() {
    let mut w = Writer::new();
    w.u8(1).list_len(1).bytes(b"image/\xff");
    let result = decode_request(&w.finish()).map(|types| types.len());
    assert_eq!(result, Err(answered(ErrorCode::BadType)));
}

#[test]
fn a_request_that_does_not_decode_is_bad() {
    let request = |version: u8, count: u32, types: &[&str]| {
        let mut w = Writer::new();
        w.u8(version).list_len(count);
        for file_type in types {
            w.str(file_type);
        }
        w.finish()
    };
    let mut trailing = request(1, 1, &["image/png"]);
    trailing.push(0);
    let mut cut = request(1, 1, &["image/png"]);
    cut.pop();
    let cases = [
        ("empty", Vec::new()),
        ("the version alone", vec![1]),
        ("version 0", request(0, 0, &[])),
        ("version 2", request(2, 0, &[])),
        ("a type cut short", cut),
        ("a byte after the types", trailing),
        ("a count past the types", request(1, 2, &["image/png"])),
        ("a forged count", request(1, u32::MAX, &["image/png"])),
        // The layout is judged before a type is, as in the Kotlin half.
        (
            "a bad type and a missing one",
            request(1, 2, &["IMAGE/PNG"]),
        ),
    ];
    for (what, payload) in cases {
        let result = decode_request(&payload).map(|types| types.len());
        assert_eq!(result, Err(PluginError::BadMessage), "{what}");
    }
}
