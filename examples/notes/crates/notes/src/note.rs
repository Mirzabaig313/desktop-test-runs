//! A note, and the form of its file.
//!
//! ```text
//! framebind-note 1
//! password app-only
//! created 1798761600000
//! title 8
//! text 23
//! Shopping
//! Milk, bread and apples.
//! ```
//!
//! The time is in milliseconds since 1970. The last two numbers are lengths in bytes, so a file
//! that was cut short is refused.

use std::time::{SystemTime, UNIX_EPOCH};

/// A random number that is never used again. It names the note's file and its password.
pub(crate) type NoteId = u64;

pub(crate) const MAX_TITLE_BYTES: usize = 512;
pub(crate) const MAX_TEXT_BYTES: usize = 128 * 1024;
/// The longest file: a full title and text, and the lines above them.
pub(crate) const MAX_FILE_BYTES: usize = MAX_TITLE_BYTES + MAX_TEXT_BYTES + 160;

const FIRST_LINE: &str = "framebind-note 1";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Note {
    pub(crate) id: NoteId,
    pub(crate) created_ms: u64,
    pub(crate) title: String,
    pub(crate) text: String,
    /// The mark that the note has a password, and how that is protected. The password itself is
    /// only in the secure storage.
    pub(crate) password: Option<Protection>,
}

/// Who can read a stored password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Protection {
    AppOnly,
    /// Other programs of the user can read and change it too. The user agreed to that for this
    /// password.
    AnyProgram,
}

impl Note {
    /// A blank note, made now.
    pub(crate) fn new(id: NoteId) -> Note {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        Note {
            id,
            created_ms: now.map_or(0, |now| now.as_millis() as u64),
            ..Note::default()
        }
    }

    pub(crate) fn is_blank(&self) -> bool {
        self.title.is_empty() && self.text.is_empty() && self.password.is_none()
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let Note { title, text, .. } = self;
        let lines = [
            FIRST_LINE.to_owned(),
            format!("password {}", word_of(self.password)),
            format!("created {}", self.created_ms),
            format!("title {}", title.len()),
            format!("text {}", text.len()),
        ];
        format!("{}\n{title}\n{text}", lines.join("\n")).into_bytes()
    }

    /// The note in a file's bytes, or `None` when they are not a whole note of this version.
    pub(crate) fn decode(id: NoteId, bytes: &[u8]) -> Option<Note> {
        if bytes.len() > MAX_FILE_BYTES {
            return None;
        }
        let (first, rest) = std::str::from_utf8(bytes).ok()?.split_once('\n')?;
        if first != FIRST_LINE {
            return None;
        }
        let (password, rest) = field(rest, "password ")?;
        let (created, rest) = field(rest, "created ")?;
        let (title_len, rest) = field(rest, "title ")?;
        let (text_len, rest) = field(rest, "text ")?;
        let (title, rest) = rest.split_at_checked(title_len.parse().ok()?)?;
        let text = rest.strip_prefix('\n')?;
        let is_whole = text.len() == text_len.parse::<usize>().ok()?;
        if !is_whole || title.len() > MAX_TITLE_BYTES || text.len() > MAX_TEXT_BYTES {
            return None;
        }
        Some(Note {
            id,
            created_ms: created.parse().ok()?,
            title: title.to_owned(),
            text: text.to_owned(),
            password: protection_of(password)?,
        })
    }
}

/// The value of the line that starts with `name`, and what follows the line.
fn field<'a>(text: &'a str, name: &str) -> Option<(&'a str, &'a str)> {
    text.strip_prefix(name)?.split_once('\n')
}

fn word_of(password: Option<Protection>) -> &'static str {
    match password {
        None => "none",
        Some(Protection::AppOnly) => "app-only",
        Some(Protection::AnyProgram) => "any-program",
    }
}

fn protection_of(word: &str) -> Option<Option<Protection>> {
    [
        None,
        Some(Protection::AppOnly),
        Some(Protection::AnyProgram),
    ]
    .into_iter()
    .find(|password| word_of(*password) == word)
}
