use crate::note::{MAX_FILE_BYTES, MAX_TEXT_BYTES, Note, Protection};

fn sample(password: Option<Protection>) -> Note {
    Note {
        id: 7,
        created_ms: 1_798_761_600_000,
        title: "Café".to_owned(),
        text: "First line\n\nThird line\n".to_owned(),
        password,
    }
}

#[test]
fn a_note_comes_back_as_it_was() {
    for password in [
        None,
        Some(Protection::AppOnly),
        Some(Protection::AnyProgram),
    ] {
        let note = sample(password);
        assert_eq!(Note::decode(7, &note.encode()), Some(note));
    }
    let blank = Note {
        id: 7,
        ..Note::default()
    };
    assert_eq!(Note::decode(7, &blank.encode()), Some(blank));
}

/// The form is a promise to files that exist already, and note.rs shows it at its top.
#[test]
fn the_form_of_version_1_is_the_one_in_the_docs() {
    let source = include_str!("../note.rs");
    let example = source.split("```").nth(1).expect("an example");
    let lines: Vec<&str> = example.lines().skip(1).collect();
    let lines = lines.iter().map(|line| line.trim_start_matches("//!"));
    let lines: Vec<&str> = lines.map(|line| line.trim_start_matches(' ')).collect();
    let file = lines[..lines.len() - 1].join("\n");
    let note = Note {
        id: 1,
        created_ms: 1_798_761_600_000,
        title: "Shopping".to_owned(),
        text: "Milk, bread and apples.".to_owned(),
        password: Some(Protection::AppOnly),
    };
    assert_eq!(String::from_utf8(note.encode()).ok(), Some(file.clone()));
    assert_eq!(Note::decode(1, file.as_bytes()), Some(note));
}

#[test]
fn a_file_that_was_cut_or_grew_is_refused() {
    let whole = sample(None).encode();
    for length in 0..whole.len() {
        assert_eq!(Note::decode(7, &whole[..length]), None, "{length} bytes");
    }
    assert_eq!(Note::decode(7, &[&whole[..], b"x"].concat()), None);
}

#[test]
fn hostile_files_are_refused() {
    let huge = usize::MAX;
    let too_long = "x".repeat(MAX_TEXT_BYTES + 1);
    let too_long_len = too_long.len();
    let files = [
        // Another version, another password word, a missing line.
        "framebind-note 2\npassword none\ncreated 0\ntitle 0\ntext 0\n\n".to_owned(),
        "framebind-note 1\npassword 1234\ncreated 0\ntitle 0\ntext 0\n\n".to_owned(),
        "framebind-note 1\ncreated 0\ntitle 0\ntext 0\n\n".to_owned(),
        // Lengths that do not fit, or cut a letter in two.
        format!("framebind-note 1\npassword none\ncreated 0\ntitle {huge}\ntext {huge}\n\n"),
        "framebind-note 1\npassword none\ncreated 0\ntitle -1\ntext 0\n\n".to_owned(),
        "framebind-note 1\npassword none\ncreated 0\ntitle 1\ntext 0\né\n".to_owned(),
        // Longer than the editor takes.
        format!(
            "framebind-note 1\npassword none\ncreated 0\ntitle 0\ntext {too_long_len}\n\n{too_long}"
        ),
    ];
    for file in &files {
        let start: String = file.chars().take(60).collect();
        assert_eq!(Note::decode(1, file.as_bytes()), None, "{start}");
    }
    assert_eq!(Note::decode(1, &[0xff; 40]), None);
    assert_eq!(Note::decode(1, &vec![b'x'; MAX_FILE_BYTES + 1]), None);
}
