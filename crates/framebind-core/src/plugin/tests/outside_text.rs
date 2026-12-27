//! The rule for text that leaves the app, against the character sets of
//! `plugins/outside-text-vectors.txt`.

use std::collections::BTreeSet;

use super::*;

const SHARED_SETS: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../plugins/outside-text-vectors.txt"
));

/// The code points of the lines `<set> = ..`. Fails on a line of another form, on a set that is
/// neither `refused` nor `blank`, and on a code point listed twice in the set.
fn shared_set(set: &str) -> BTreeSet<u32> {
    let mut codes = BTreeSet::new();
    for line in SHARED_SETS.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, range) = line
            .split_once(" = ")
            .unwrap_or_else(|| panic!("{line:?} is not `SET = CODES`"));
        assert!(matches!(name, "refused" | "blank"), "{line:?}: no such set");
        if name != set {
            continue;
        }
        let (first, last) = range.split_once("..").unwrap_or((range, range));
        for code in code_point(first)..=code_point(last) {
            assert!(codes.insert(code), "U+{code:04X} is listed twice");
        }
    }
    codes
}

fn code_point(hex: &str) -> u32 {
    assert!(hex.len() >= 4, "{hex:?} has under 4 digits");
    u32::from_str_radix(hex, 16).unwrap_or_else(|_| panic!("{hex:?} is not a code point"))
}

/// Every character there is for which `holds` is true.
fn characters(holds: impl Fn(&str) -> bool) -> BTreeSet<u32> {
    ('\0'..=char::MAX)
        .filter(|c| holds(c.encode_utf8(&mut [0; 4])))
        .map(u32::from)
        .collect()
}

#[test]
fn refused_characters_match_the_shared_set() {
    let refused =
        characters(|text| check_outside_text(text, 4) == Err(OutsideTextError::BadCharacter));
    assert_eq!(refused, shared_set("refused"));
}

#[test]
fn blank_characters_match_the_shared_set() {
    assert_eq!(
        characters(|text| !shows_something(text)),
        shared_set("blank")
    );
}

#[test]
fn a_refused_character_is_found_anywhere() {
    for code in shared_set("refused") {
        let c = char::from_u32(code).expect("a listed code point is a character");
        for text in [format!("{c}ab"), format!("a{c}b"), format!("ab{c}")] {
            assert_eq!(
                check_outside_text(&text, text.len()),
                Err(OutsideTextError::BadCharacter),
                "U+{code:04X}"
            );
        }
    }
}

#[test]
fn a_text_at_the_limit_passes() {
    assert_eq!(check_outside_text("", 0), Ok(()));
    assert_eq!(check_outside_text("abcd", 4), Ok(()));
    assert_eq!(
        check_outside_text("abcde", 4),
        Err(OutsideTextError::TooLong)
    );
}

#[test]
fn the_limit_counts_bytes() {
    assert_eq!(check_outside_text("\u{1F600}", 4), Ok(()));
    assert_eq!(
        check_outside_text("\u{1F600}", 3),
        Err(OutsideTextError::TooLong)
    );
}

#[test]
fn length_is_checked_before_characters() {
    assert_eq!(
        check_outside_text("abcd\n", 4),
        Err(OutsideTextError::TooLong)
    );
}

#[test]
fn blank_titles_show_nothing() {
    for text in ["", "   ", " \u{200D}\u{A0}\u{FE0F}\u{2800}"] {
        assert!(!shows_something(text), "{text:?}");
    }
}

#[test]
fn one_visible_character_shows_something() {
    for text in ["a", " a", "\u{2800}a\u{200D}", "\u{1F600}\u{FE0F}"] {
        assert!(shows_something(text), "{text:?}");
    }
}

#[test]
fn an_outside_text_error_is_a_fixed_sentence() {
    let sentence = |error: OutsideTextError| error.to_string();
    assert_eq!(sentence(OutsideTextError::TooLong), "the text is too long");
    assert_eq!(
        sentence(OutsideTextError::BadCharacter),
        "the text holds a character that is not allowed"
    );
}

#[test]
fn the_lock_screen_is_hidden_by_default() {
    assert_eq!(LockScreen::default(), LockScreen::Hidden);
}

#[test]
fn lock_screen_debug_prints_no_title() {
    let public_title = Some("SECRET-PUBLIC");
    assert_eq!(
        format!(
            "{:?}",
            LockScreen::ShownUnlessUserHidesContent { public_title }
        ),
        "ShownUnlessUserHidesContent { public_title_len: Some(13) }"
    );
    assert_eq!(format!("{:?}", LockScreen::Hidden), "Hidden");
    assert_eq!(format!("{:?}", LockScreen::Shown), "Shown");
}
