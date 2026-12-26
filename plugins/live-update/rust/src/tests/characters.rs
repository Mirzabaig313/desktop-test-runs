use crate::validate::validate_channel_name;
use crate::{ContentError, Field, LiveContent, LockScreen};

use super::titled_as;

/// Every class of character the plugin refuses, one or more of each: C0 controls (NUL, bell, tab,
/// line feed, carriage return, escape), DEL, C1 controls, the line and paragraph separators,
/// the direction marks, and the bidirectional embedding, override and isolate characters.
const FORBIDDEN: &[char] = &[
    '\u{0}', '\u{7}', '\t', '\n', '\r', '\u{1b}', '\u{1f}', '\u{7f}', '\u{80}', '\u{85}', '\u{9f}',
    '\u{2028}', '\u{2029}', '\u{200E}', '\u{200F}', '\u{061C}', '\u{202A}', '\u{202B}', '\u{202C}',
    '\u{202D}', '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

/// Characters that hide a text or pad it with nothing: zero-width space, word joiner, byte order
/// mark, soft hyphen and the Hangul fillers. A zero-width joiner (U+200D) and a zero-width
/// non-joiner (U+200C) are not here: emoji and several scripts need them.
const INVISIBLE: &[char] = &[
    '\u{200B}', '\u{2060}', '\u{FEFF}', '\u{00AD}', '\u{3164}', '\u{115F}', '\u{1160}', '\u{FFA0}',
];

/// Characters just outside each refused range, and the two joiners: all of them are accepted.
const ACCEPTED_NEIGHBOURS: &[char] = &[
    '\u{2027}', '\u{202F}', '\u{2065}', '\u{206A}', '\u{061B}', '\u{061D}', '\u{200D}', '\u{200C}',
    '\u{00A0}', '\u{2000}', '\u{200A}', '\u{2010}', '\u{E000}',
];

/// What each text field answers to `text`, as `(field, result)`.
fn answers(text: &str) -> Vec<(Field, Result<(), ContentError>)> {
    let leaked: &'static str = text.to_owned().leak();
    let in_title = LiveContent {
        title: text.to_owned(),
        ..LiveContent::default()
    };
    let in_text = LiveContent {
        text: Some(text.to_owned()),
        ..titled_as("Uploading")
    };
    let in_chip = LiveContent {
        chip_text: Some(text.to_owned()),
        ..titled_as("Uploading")
    };
    let in_public_title = LiveContent {
        lock_screen: LockScreen::ShownUnlessUserHidesContent {
            public_title: Some(leaked),
        },
        ..titled_as("Uploading")
    };
    vec![
        (Field::Title, in_title.validate()),
        (Field::Text, in_text.validate()),
        (Field::ChipText, in_chip.validate()),
        (Field::PublicTitle, in_public_title.validate()),
        (Field::ChannelName, validate_channel_name(text)),
    ]
}

/// Checks that every character of `chars` is refused in every text field, alone and at the start,
/// middle and end of a text.
fn assert_refused_everywhere(chars: &[char]) {
    for &c in chars {
        for text in [
            format!("a{c}b"),
            c.to_string(),
            format!("{c}ab"),
            format!("ab{c}"),
        ] {
            for (field, result) in answers(&text) {
                assert_eq!(
                    result,
                    Err(ContentError::BadCharacter(field)),
                    "U+{:04X} in {field}",
                    u32::from(c)
                );
            }
        }
    }
}

#[test]
fn every_forbidden_character_is_refused_in_every_text() {
    assert_refused_everywhere(FORBIDDEN);
}

#[test]
fn every_invisible_character_is_refused_in_every_text() {
    assert_refused_everywhere(INVISIBLE);
}

#[test]
fn characters_next_to_a_refused_range_are_accepted() {
    for &c in ACCEPTED_NEIGHBOURS {
        for (field, result) in answers(&format!("a{c}b")) {
            assert_eq!(result, Ok(()), "U+{:04X} in {field}", u32::from(c));
        }
    }
}

#[test]
fn ordinary_text_is_accepted_in_every_text() {
    for text in [
        "Uploading 3 files",
        "Héllo ☃ 😀 日本語",
        "مرحبا بالعالم",
        "40% done, 2 of 3.",
        "a\u{200D}b\u{00A0}c",
        // An emoji sequence joined by zero-width joiners, and a flag and a keycap.
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
        "\u{1F1E9}\u{1F1EA} 1\u{FE0F}\u{20E3}",
        // Persian with a zero-width non-joiner.
        "\u{0645}\u{06CC}\u{200C}\u{062E}\u{0648}\u{0627}\u{0647}\u{0645}",
    ] {
        for (field, result) in answers(text) {
            assert_eq!(result, Ok(()), "{text:?} in {field}");
        }
    }
}

#[test]
fn a_forbidden_character_is_refused_not_cut() {
    let content = LiveContent {
        title: "line one\nline two".to_owned(),
        ..LiveContent::default()
    };
    assert_eq!(
        content.validate(),
        Err(ContentError::BadCharacter(Field::Title))
    );
}

#[test]
fn length_is_checked_before_characters() {
    let content = LiveContent {
        title: format!("{}\n", "a".repeat(200)),
        ..LiveContent::default()
    };
    assert_eq!(content.validate(), Err(ContentError::TooLong(Field::Title)));
}
