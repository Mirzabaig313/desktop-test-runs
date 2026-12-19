//! Checks `plugins/file-picker/wire-vectors.txt` against this crate. The request is written by
//! `wire::encode_request`; the replies are read by `wire::decode_reply`, and `reply_with` stands
//! for the platform half, which writes them.

use framebind_core::plugin::{PluginError, Reader};

use super::{closed_reply, code, delivered, fields, reply_with};
use crate::{MAX_PICKED_FILE_BYTES, MAX_TYPES, PickError, PickOptions, wire};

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
        let vector = if in_invalid {
            Vector {
                name,
                line,
                fields: "",
                hex: middle,
                reason: last,
            }
        } else {
            Vector {
                name,
                line,
                fields: middle,
                hex: last,
                reason: "",
            }
        };
        if in_invalid {
            invalid.push(vector);
        } else {
            valid.push(vector);
        }
    }
    (valid, invalid)
}

/// The units of `text` with each `{n}` replaced by the unit before it repeated n times in all;
/// a unit is `width` characters.
fn expand(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('{') {
            let (count, tail) = after.split_once('}').expect("a closing brace");
            let count: usize = count.parse().expect("a count");
            let unit = out.split_off(out.len() - width);
            out.push_str(&unit.repeat(count));
            rest = tail;
        } else {
            let unit = rest.chars().next().expect("not empty");
            out.push(unit);
            rest = &rest[unit.len_utf8()..];
        }
    }
    out
}

/// The bytes a hex field gives; `-` is none.
fn bytes(hex: &str) -> Vec<u8> {
    if hex == "-" {
        return Vec::new();
    }
    let hex = expand(hex, 2);
    assert_eq!(hex.len() % 2, 0, "two digits per byte");
    assert!(
        hex.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "lowercase hex"
    );
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).expect("two hex digits"))
        .collect()
}

/// A text field's value; `-` is empty.
fn text(value: &str) -> String {
    if value == "-" {
        String::new()
    } else {
        expand(value, 1)
    }
}

/// The `key=value` pairs of a valid line's fields.
fn pairs(fields: &str) -> Vec<(&str, &str)> {
    fields
        .split(" | ")
        .map(|pair| pair.split_once('=').expect("key=value"))
        .collect()
}

/// The types a request line's fields name.
fn types_of(fields: &str) -> Vec<String> {
    let pairs = pairs(fields);
    assert_eq!(pairs.len(), 1, "{fields}");
    assert_eq!(pairs[0].0, "types");
    match pairs[0].1 {
        "-" => Vec::new(),
        list => list.split(',').map(text).collect(),
    }
}

/// What a reply line's fields describe: `None` for a closed picker, else name, type and bytes.
fn reply_of(fields: &str) -> Option<(String, String, Vec<u8>)> {
    let pairs = pairs(fields);
    if pairs == [("result", "closed")] {
        return None;
    }
    let keys: Vec<&str> = pairs.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys, ["result", "name", "type", "data"], "{fields}");
    assert_eq!(pairs[0].1, "picked");
    Some((text(pairs[1].1), text(pairs[2].1), bytes(pairs[3].1)))
}

/// What the platform half writes for what a reply line describes.
fn encode_reply(reply: &Option<(String, String, Vec<u8>)>) -> Vec<u8> {
    match reply {
        None => closed_reply(),
        Some((name, file_type, data)) => reply_with(name, file_type, data),
    }
}

#[test]
fn vectors_decode_and_encode() {
    let (valid, _) = vectors();
    let replies: Vec<&Vector> = valid.iter().filter(|v| v.name == "pick-reply").collect();
    assert_eq!(replies.len(), 7, "every reply line is read");
    for v in replies {
        let expected = reply_of(v.fields);
        let message = bytes(v.hex);
        assert_eq!(encode_reply(&expected), message, "{}", v.line);
        let file = wire::decode_reply(delivered(message), MAX_PICKED_FILE_BYTES)
            .unwrap_or_else(|e| panic!("{e:?}: {}", v.line));
        assert_eq!(file.as_ref().map(fields), expected, "{}", v.line);
    }
}

#[test]
fn the_request_lines_encode_their_types() {
    let (valid, _) = vectors();
    let requests: Vec<&Vector> = valid.iter().filter(|v| v.name == "pick").collect();
    assert_eq!(requests.len(), 6, "every request line is read");
    for v in requests {
        let types = types_of(v.fields);
        let borrowed: Vec<&str> = types.iter().map(String::as_str).collect();
        let options = PickOptions::new()
            .with_types(&borrowed)
            .expect("valid types");
        assert_eq!(wire::encode_request(&options), bytes(v.hex), "{}", v.line);
    }
}

/// The types of a request message, read with the codec; its version must be 1.
fn read_types(message: &[u8]) -> Vec<String> {
    let mut reader = Reader::new(message);
    assert_eq!(reader.u8().expect("a version"), 1);
    let count = reader.list_len(4).expect("a count");
    let types = (0..count)
        .map(|_| reader.str().expect("a type").to_owned())
        .collect();
    reader.finish().expect("nothing after the types");
    types
}

#[test]
fn every_refused_request_is_a_bad_type() {
    let (_, invalid) = vectors();
    let refused: Vec<&Vector> = invalid.iter().filter(|v| v.name == "pick").collect();
    assert_eq!(refused.len(), 13, "every refused request line is read");
    for v in &refused {
        assert_eq!(v.reason, "BadType", "{}", v.line);
        let types = read_types(&bytes(v.hex));
        let borrowed: Vec<&str> = types.iter().map(String::as_str).collect();
        let result = PickOptions::new().with_types(&borrowed).map(drop);
        assert_eq!(result, Err(PickError::BadType), "{}", v.line);
    }
    assert!(
        refused
            .iter()
            .any(|v| read_types(&bytes(v.hex)).len() == MAX_TYPES + 1),
        "a line has one type too many"
    );
}

#[test]
fn every_refused_reply_has_its_error() {
    let (_, invalid) = vectors();
    let refused: Vec<&Vector> = invalid.iter().filter(|v| v.name == "pick-reply").collect();
    assert_eq!(refused.len(), 19, "every refused reply line is read");
    for v in refused {
        let expected = match v.reason {
            "Unreadable" => PickError::Unreadable,
            "TooLarge" => PickError::TooLarge,
            other => panic!("a refusal: {other}"),
        };
        let result = wire::decode_reply(delivered(bytes(v.hex)), MAX_PICKED_FILE_BYTES)
            .map(|file| file.is_some());
        assert_eq!(result, Err(expected), "{}", v.line);
    }
}

#[test]
fn the_error_codes_match_the_file() {
    let rows: Vec<(i32, &str)> = VECTORS
        .lines()
        .filter_map(|line| line.strip_prefix("#   code "))
        .map(|row| {
            let (number, rest) = row.split_once(' ').expect("a number and a name");
            let error = rest.split_whitespace().last().expect("an error");
            (number.parse().expect("a code"), error)
        })
        .collect();
    assert_eq!(rows.len(), 5, "{rows:?}");
    for (number, error) in rows {
        let mapped = crate::PickError::from_plugin(code(number));
        assert_eq!(format!("PickError::{mapped:?}"), error, "code {number}");
    }
    assert_eq!(
        crate::PickError::from_plugin(PluginError::Missing),
        PickError::Unavailable
    );
}

#[test]
fn the_pick_method_number_matches_the_file() {
    let line = VECTORS
        .lines()
        .find(|line| line.starts_with("#   pick     ("))
        .expect("the file names its method");
    let number = line
        .split('(')
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .expect("a number in parentheses");
    assert_eq!(number, wire::PICK.to_string());
}
