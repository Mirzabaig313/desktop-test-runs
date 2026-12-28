use crate::note::{Note, Protection};
use crate::search::{first_words, matches, row_label, row_title};

fn note(title: &str, text: &str) -> Note {
    Note {
        title: title.to_owned(),
        text: text.to_owned(),
        ..Note::default()
    }
}

#[test]
fn a_search_reads_titles_and_texts_in_any_case() {
    let trip = note("Trip to Éire", "Pack the rain coat");
    for query in ["trip", "ÉIRE", " rain ", ""] {
        assert!(matches(&trip, query), "{query}");
    }
    assert!(!matches(&trip, "sun"));
}

#[test]
fn a_row_shows_the_first_line_with_words() {
    assert_eq!(first_words(&note("", "\n  \n  Milk\nBread")), "Milk");
    assert_eq!(first_words(&note("", " \n")), "No text");
    assert_eq!(
        first_words(&note("", &"é".repeat(500))).chars().count(),
        100
    );
    assert_eq!(row_title(&note("  ", "Milk")), "Untitled");
}

#[test]
fn a_screen_reader_hears_that_a_note_has_a_password() {
    let locked = Note {
        password: Some(Protection::AppOnly),
        ..note("Router", "")
    };
    assert_eq!(row_label(&locked), "Router, has a password");
    assert_eq!(row_label(&note("Router", "")), "Router");
}
