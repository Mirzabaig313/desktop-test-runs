//! Checks `plugins/connectivity/wire-vectors.txt` against this crate. The request is written by
//! `connectivity`; the replies and events are read by `wire`, and `encode` stands for the platform
//! half, which writes them.

use framebind_core::plugin::PluginError;

use crate::wire;
use crate::{Connectivity, NetworkKind};

use super::{Phone, STATE, ask, encode};

const VECTORS: &str = include_str!("../../../wire-vectors.txt");

/// One line of the file: its name, then the fields and hex of a valid line, or the hex and
/// refusal of an invalid one.
struct Vector {
    name: &'static str,
    line: &'static str,
    fields: &'static str,
    hex: &'static str,
    reason: &'static str,
}

/// The valid lines (`fields` set) and the invalid lines (`reason` set), in file order.
fn vectors() -> (Vec<Vector>, Vec<Vector>) {
    let (mut valid, mut invalid) = (Vec::new(), Vec::new());
    let mut in_invalid = false;
    for line in VECTORS.lines() {
        if line == "# invalid" {
            in_invalid = true;
            continue;
        }
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(" => ").collect();
        assert_eq!(parts.len(), 3, "{line}");
        let (name, middle, last) = (parts[0], parts[1], parts[2]);
        if in_invalid {
            invalid.push(Vector {
                name,
                line,
                fields: "",
                hex: middle,
                reason: last,
            });
        } else {
            valid.push(Vector {
                name,
                line,
                fields: middle,
                hex: last,
                reason: "",
            });
        }
    }
    (valid, invalid)
}

/// The bytes a hex field gives; `-` is none.
fn bytes(hex: &str) -> Vec<u8> {
    if hex == "-" {
        return Vec::new();
    }
    assert_eq!(hex.len() % 2, 0, "two digits per byte: {hex}");
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("lowercase hex"))
        .collect()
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
fn state(fields: &str) -> Connectivity {
    let pairs: Vec<(&str, &str)> = fields
        .split(" | ")
        .map(|pair| pair.split_once('=').expect("key=value"))
        .collect();
    let keys: Vec<&str> = pairs.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys, ["online", "metered", "kind"], "{fields}");
    Connectivity::new(flag(pairs[0].1), flag(pairs[1].1), kind(pairs[2].1))
}

/// Whether `name` is a message the platform half writes and this crate reads.
fn is_read_here(name: &str) -> bool {
    matches!(name, "state-reply" | "changed")
}

#[test]
fn vectors_decode_and_encode() {
    let (valid, _) = vectors();
    let read: Vec<&Vector> = valid.iter().filter(|v| is_read_here(v.name)).collect();
    assert_eq!(read.len(), 11, "every reply and event line is read");
    for v in read {
        let expected = state(v.fields);
        assert_eq!(wire::read_state(&bytes(v.hex)), Ok(expected), "{}", v.line);
        assert_eq!(encode(expected), bytes(v.hex), "{}", v.line);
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
    let calls = phone.calls();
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
