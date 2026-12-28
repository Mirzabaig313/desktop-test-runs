//! Which notes a search finds, and the words a row shows.

use crate::note::Note;

/// The most characters of a note's text in its row.
const MAX_ROW_CHARS: usize = 100;

/// Whether the title or the text holds `query`, in capitals or not. A password is never searched:
/// a note does not hold it.
pub(crate) fn matches(note: &Note, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    note.title.to_lowercase().contains(&query) || note.text.to_lowercase().contains(&query)
}

pub(crate) fn row_title(note: &Note) -> String {
    let title = note.title.trim();
    if title.is_empty() { "Untitled" } else { title }.to_owned()
}

/// The first line with words in it.
pub(crate) fn first_words(note: &Note) -> String {
    let line = note
        .text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty());
    line.unwrap_or("No text")
        .chars()
        .take(MAX_ROW_CHARS)
        .collect()
}

/// The row's name for a screen reader, which does not read the icon.
pub(crate) fn row_label(note: &Note) -> String {
    let title = row_title(note);
    if note.password.is_some() {
        format!("{title}, has a password")
    } else {
        title
    }
}
