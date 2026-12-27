//! The file's bytes: what the writer makes, and every way the reader refuses a file.

use framebind_test::wire_vectors::hex_field;

use super::*;

/// The lines of `file-vectors.txt` with `parts` parts: 2 for a file that is read, 3 for one that is
/// refused.
fn vectors(parts: usize) -> Vec<Vec<&'static str>> {
    let lines: Vec<Vec<&str>> = include_str!("../../file-vectors.txt")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split(" => ").collect())
        .filter(|line: &Vec<&str>| line.len() == parts)
        .collect();
    assert!(lines.len() > 3, "{} lines of {parts} parts", lines.len());
    lines
}

fn bytes(vector: &[&str]) -> Vec<u8> {
    hex_field(vector[1]).expect(vector[0])
}

fn entries(values: &[(&str, Value)]) -> Entries {
    let mut entries = Entries::default();
    for (key, value) in values {
        assert_eq!(entries.set(key, value.clone()), Ok(true), "{key}");
    }
    entries
}

/// A file with one entry of these raw parts.
fn file_with(key: &[u8], kind: u8, value: &[u8]) -> Vec<u8> {
    let mut file = b"FBS\x01\x01\x00".to_vec();
    file.push(key.len() as u8);
    file.extend_from_slice(key);
    file.push(kind);
    push_u16(&mut file, value.len());
    file.extend_from_slice(value);
    file
}

fn refusal(file: &[u8]) -> Option<SettingsError> {
    Entries::decode(file).err()
}

#[test]
fn each_type_round_trips() {
    let settings = entries(&[
        // Not in the order of the keys, which the file has.
        ("scale", Value::F64(1.5)),
        ("dark", Value::Bool(true)),
        ("name", Value::Text("Zo\u{eb}".into())),
        ("count", Value::I64(-2)),
    ]);
    let vectors = vectors(2);
    let vector = vectors.iter().find(|v| v[0] == "each-type");
    let file = bytes(vector.expect("the vector"));
    assert_eq!(settings.encode(), file);
    assert!(Entries::decode(&file).is_ok_and(|read| read == settings));
}

#[test]
fn an_accepted_file_is_written_the_same() {
    for vector in vectors(2) {
        let file = bytes(&vector);
        let Ok(read) = Entries::decode(&file) else {
            panic!("{} is refused", vector[0]);
        };
        assert_eq!(read.encode(), file, "{}", vector[0]);
    }
}

#[test]
fn keys_are_written_sorted() {
    let one = entries(&[("b", Value::Bool(true)), ("a", Value::Bool(false))]);
    let other = entries(&[("a", Value::Bool(false)), ("b", Value::Bool(true))]);
    assert_eq!(one.encode(), other.encode());
    let file = one.encode();
    let first_key = file[HEADER_BYTES + 1];
    assert_eq!(first_key, b'a');
}

#[test]
fn every_damaged_vector_is_refused() {
    for vector in vectors(3) {
        let expected = match vector[2] {
            "Corrupt" => SettingsError::Corrupt,
            "UnknownVersion" => SettingsError::UnknownVersion,
            other => panic!("{}: unknown error {other}", vector[0]),
        };
        assert_eq!(refusal(&bytes(&vector)), Some(expected), "{}", vector[0]);
    }
}

#[test]
fn a_truncated_file_is_corrupt() {
    for vector in vectors(2) {
        let file = bytes(&vector);
        for len in 0..file.len() {
            let cut = refusal(&file[..len]);
            assert_eq!(cut, Some(SettingsError::Corrupt), "{} at {len}", vector[0]);
        }
    }
}

#[test]
fn trailing_bytes_are_corrupt() {
    for vector in vectors(2) {
        let mut file = bytes(&vector);
        file.push(0);
        assert_eq!(
            refusal(&file),
            Some(SettingsError::Corrupt),
            "{}",
            vector[0]
        );
    }
}

#[test]
fn a_changed_byte_never_reads_loosely() {
    for vector in vectors(2) {
        let file = bytes(&vector);
        for at in 0..file.len() {
            for byte in 0..=u8::MAX {
                let mut changed = file.clone();
                changed[at] = byte;
                if let Ok(read) = Entries::decode(&changed) {
                    assert_eq!(read.encode(), changed, "{} at {at}", vector[0]);
                }
            }
        }
    }
}

#[test]
fn a_duplicate_key_is_corrupt() {
    let one = file_with(b"a", BOOL, &[1]);
    let mut twice = one.clone();
    twice.extend_from_slice(&one[HEADER_BYTES..]);
    twice[MARKER.len() + 1] = 2;
    assert_eq!(refusal(&twice), Some(SettingsError::Corrupt));
}

#[test]
fn a_number_that_is_not_finite_is_refused() {
    for number in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let file = file_with(b"a", F64, &number.to_le_bytes());
        assert_eq!(refusal(&file), Some(SettingsError::Corrupt));
        let set = Entries::default().set("a", Value::F64(number));
        assert_eq!(set, Err(SettingsError::NotFinite));
    }
    let extremes = [f64::MAX, f64::MIN, f64::MIN_POSITIVE, 5e-324];
    for number in extremes {
        let file = file_with(b"a", F64, &number.to_le_bytes());
        assert_eq!(refusal(&file), None);
    }
}

#[test]
fn a_text_past_its_limit_is_refused() {
    let longest = "a".repeat(MAX_SETTING_TEXT_BYTES);
    assert_eq!(refusal(&file_with(b"a", TEXT, longest.as_bytes())), None);
    let too_long = longest + "a";
    let file = file_with(b"a", TEXT, too_long.as_bytes());
    assert_eq!(refusal(&file), Some(SettingsError::Corrupt));
    let set = Entries::default().set("a", Value::Text(too_long));
    assert_eq!(set, Err(SettingsError::TooLarge));
}

#[test]
fn a_key_past_its_limit_is_refused() {
    let longest = "k".repeat(crate::MAX_SETTING_KEY_BYTES);
    assert_eq!(refusal(&file_with(longest.as_bytes(), BOOL, &[1])), None);
    let too_long = longest + "k";
    let file = file_with(too_long.as_bytes(), BOOL, &[1]);
    assert_eq!(refusal(&file), Some(SettingsError::Corrupt));
    let set = Entries::default().set(&too_long, Value::Bool(true));
    assert_eq!(set, Err(SettingsError::BadKey));
}

#[test]
fn an_uppercase_key_is_refused() {
    for key in ["A", "aB", "", ".a", "a b", "a/b", "\u{e4}", "a\0"] {
        let set = Entries::default().set(key, Value::Bool(true));
        assert_eq!(set, Err(SettingsError::BadKey), "{key:?}");
        assert_eq!(Entries::default().remove(key), Err(SettingsError::BadKey));
        let file = file_with(key.as_bytes(), BOOL, &[1]);
        assert_eq!(refusal(&file), Some(SettingsError::Corrupt), "{key:?}");
    }
    let every_character = "az09._-";
    assert!(is_key(every_character));
}

#[test]
fn the_entry_bound_refuses_a_new_key() {
    let mut full = Entries::default();
    for index in 0..MAX_SETTINGS {
        let set = full.set(&format!("k{index}"), Value::Bool(true));
        assert_eq!(set, Ok(true));
    }
    assert_eq!(full.set("new", Value::I64(1)), Err(SettingsError::Full));
    assert_eq!(full.len(), MAX_SETTINGS, "a refusal adds nothing");
    assert_eq!(full.set("k0", Value::I64(1)), Ok(true), "a known key fits");
    assert_eq!(refusal(&full.encode()), None);
    assert_eq!(full.remove("k0"), Ok(true));
    assert_eq!(full.set("new", Value::I64(1)), Ok(true));
}

#[test]
fn the_size_bound_refuses_a_change() {
    let mut full = Entries::default();
    let longest = "a".repeat(MAX_SETTING_TEXT_BYTES);
    let mut index = 0;
    while full.set(&format!("k{index:03}"), Value::Text(longest.clone())) == Ok(true) {
        index += 1;
    }
    let left = MAX_SETTINGS_FILE_BYTES - full.encode().len();
    assert!(
        left < MAX_SETTING_TEXT_BYTES + ENTRY_FRAME_BYTES + 4,
        "{left}"
    );
    let last = left - ENTRY_FRAME_BYTES - 1;
    let too_much = Value::Text("a".repeat(last + 1));
    assert_eq!(full.set("z", too_much), Err(SettingsError::Full));
    assert_eq!(full.set("z", Value::Text("a".repeat(last))), Ok(true));
    let file = full.encode();
    assert_eq!(file.len(), MAX_SETTINGS_FILE_BYTES);
    assert_eq!(refusal(&file), None, "the largest file is read");
    // A value that grows is counted without the one it replaces.
    let same_size = Value::Text("b".repeat(last));
    assert_eq!(full.set("z", same_size), Ok(true));
}

#[test]
fn the_version_is_judged_before_the_size() {
    let mut file = vec![0; MAX_SETTINGS_FILE_BYTES + 1];
    assert_eq!(refusal(&file), Some(SettingsError::Corrupt), "no marker");
    file[..4].copy_from_slice(b"FBS\x01");
    assert_eq!(refusal(&file), Some(SettingsError::Corrupt), "too large");
    file[3] = 2;
    assert_eq!(refusal(&file), Some(SettingsError::UnknownVersion));
    file[3] = 0;
    assert_eq!(refusal(&file), Some(SettingsError::Corrupt), "version 0");
}

/// Entries that are all good and one byte too many in all: only the size speaks against them.
#[test]
fn a_whole_file_past_the_cap_is_corrupt() {
    let mut file = b"FBS\x01\x11\x00".to_vec();
    for index in 0..17_u8 {
        let left = MAX_SETTINGS_FILE_BYTES + 1 - file.len();
        let len = (left - ENTRY_FRAME_BYTES - 1).min(3_900);
        let len = if index == 16 {
            left - ENTRY_FRAME_BYTES - 1
        } else {
            len
        };
        file.extend_from_slice(&[1, b'a' + index, TEXT]);
        push_u16(&mut file, len);
        file.resize(file.len() + len, b'x');
    }
    assert_eq!(file.len(), MAX_SETTINGS_FILE_BYTES + 1);
    assert_eq!(refusal(&file), Some(SettingsError::Corrupt));
    // The same file one byte shorter is read.
    file.pop();
    let last_len = file.len() - file.iter().rposition(|b| *b != b'x').expect("a length") - 1;
    let at = file.len() - last_len - 2;
    file[at..at + 2].copy_from_slice(&(last_len as u16).to_le_bytes());
    assert_eq!(refusal(&file), None);
}

#[test]
fn a_value_that_is_there_changes_nothing() {
    let mut settings = entries(&[("a", Value::I64(1))]);
    assert_eq!(settings.set("a", Value::I64(1)), Ok(false));
    assert_eq!(settings.set("a", Value::F64(0.0)), Ok(true), "another type");
    assert_eq!(settings.set("a", Value::F64(0.0)), Ok(false));
    assert_eq!(settings.set("a", Value::F64(-0.0)), Ok(true), "other bits");
    assert_eq!(settings.remove("b"), Ok(false));
    assert!(settings.clear());
    assert!(!settings.clear());
}
