//! Checks `plugins/connectivity/wire-vectors.txt` against this crate. The request is written by
//! `connectivity`; the replies and events are read by `wire`, and `platform`'s own tests
//! write them.

use framebind_core::plugin::PluginError;
use framebind_test::plugin::sent_calls;
use framebind_test::wire_vectors::{Vector, hex_field, pairs, sections};

use crate::wire;
use crate::{Connectivity, NetworkKind};

use super::{Phone, STATE, ask};

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// The valid lines and the invalid lines of the file, in file order.
pub(crate) fn vectors() -> (Vec<Vector<'static>>, Vec<Vector<'static>>) {
    sections(VECTORS).expect("every vector line has three parts")
}

/// The bytes a hex field gives; `-` is none.
pub(crate) fn bytes(hex: &str) -> Vec<u8> {
    hex_field(hex).unwrap_or_else(|e| panic!("{e}: {hex}"))
}

fn flag(value: &str) -> bool {
    match value {
        "true" => true,
        "false" => false,
        other => panic!("a flag: {other}"),
    }
}

fn kind(value: &str) -> NetworkKind {
    match value {
        "none" => NetworkKind::None,
        "wifi" => NetworkKind::Wifi,
        "cellular" => NetworkKind::Cellular,
        "wired" => NetworkKind::Wired,
        "other" => NetworkKind::Other,
        other => panic!("a kind: {other}"),
    }
}

/// The state that a valid line's fields describe.
pub(crate) fn state(fields: &str) -> Connectivity {
    let pairs = pairs(fields).unwrap_or_else(|e| panic!("{e}: {fields}"));
    let keys: Vec<&str> = pairs.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys, ["online", "metered", "kind"], "{fields}");
    Connectivity::new(flag(pairs[0].1), flag(pairs[1].1), kind(pairs[2].1))
}

/// Whether `name` is a message the platform half writes and this crate reads.
fn is_read_here(name: &str) -> bool {
    matches!(name, "state-reply" | "changed")
}

#[test]
fn every_reply_and_event_line_decodes() {
    let (valid, _) = vectors();
    let read: Vec<&Vector> = valid.iter().filter(|v| is_read_here(v.name)).collect();
    assert_eq!(read.len(), 11, "every reply and event line is read");
    for v in read {
        let expected = state(v.fields);
        assert_eq!(wire::read_state(&bytes(v.hex)), Ok(expected), "{}", v.line);
    }
}

#[test]
fn the_state_request_matches_its_vector() {
    let (valid, invalid) = vectors();
    let requests: Vec<&Vector> = valid.iter().filter(|v| v.name == "state").collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].fields, "-");
    let mut phone = Phone::silent();
    assert_eq!(ask(&mut phone), None, "no answer yet");
    let sent = phone.received();
    let calls = sent_calls(&sent);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, STATE);
    assert_eq!(calls[0].payload, bytes(requests[0].hex));
    for v in invalid.iter().filter(|v| v.name == "state") {
        assert_ne!(calls[0].payload, bytes(v.hex), "{}", v.line);
    }
}

#[test]
fn every_refused_line_is_bad_message() {
    let (_, invalid) = vectors();
    let refused: Vec<&Vector> = invalid.iter().filter(|v| is_read_here(v.name)).collect();
    assert_eq!(
        refused.len(),
        17,
        "every refused reply and event line is read"
    );
    for v in refused {
        assert_eq!(v.reason, "BadMessage", "{}", v.line);
        assert_eq!(
            wire::read_state(&bytes(v.hex)),
            Err(PluginError::BadMessage),
            "{}",
            v.line
        );
    }
}

#[test]
fn the_valid_lines_cover_every_kind_and_flag() {
    let (valid, _) = vectors();
    for name in ["state-reply", "changed"] {
        let states: Vec<Connectivity> = valid
            .iter()
            .filter(|v| v.name == name)
            .map(|v| state(v.fields))
            .collect();
        for k in ["none", "wifi", "cellular", "wired", "other"] {
            assert!(states.iter().any(|s| s.kind == kind(k)), "{name}: {k}");
        }
        for value in [false, true] {
            assert!(states.iter().any(|s| s.online == value), "{name}: online");
            assert!(states.iter().any(|s| s.metered == value), "{name}: metered");
        }
    }
}
