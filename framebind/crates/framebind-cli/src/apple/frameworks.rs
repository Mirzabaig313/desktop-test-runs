//! The system frameworks the app's crates ask for. A Rust crate's own `#[link(kind = "framework")]`
//! does not reach the `swiftc` link of a static library, so a crate that calls a framework names it
//! in its `Cargo.toml`, and the route adds the names to the ones every app links:
//!
//! ```toml
//! [package.metadata.framebind.apple]
//! frameworks = ["Network"]
//! ```
//!
//! The crates are the ones cargo reported for the Apple crate's build (`manifest_path` of each
//! `compiler-artifact` line), so a crate of another platform's half adds nothing. `cargo metadata`
//! is not used: it reports the crates of every platform, and its report can pass what the tool keeps
//! of an output (`MAX_CAPTURE_BYTES`), as this repository's does.
//!
//! No TOML parser is part of the tool. A manifest is walked statement by statement, each value over
//! all its lines, so a table in a text or in a list is not read as one. The table is read in every
//! spelling with a header or dotted keys (cargo writes a published crate's `Cargo.toml` anew, always
//! with the header above); an inline table that holds the names is refused, not passed over. A
//! dependency writes the names, so each one is checked before it reaches a command line: ASCII
//! letters and digits, at most [`MAX_NAME_CHARS`], and at most [`MAX_FRAMEWORKS`] for an app.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::steps::Build;
use crate::exit::Failure;

/// The table and the key a crate names its frameworks under, as one dotted key.
const KEY: &str = "package.metadata.framebind.apple.frameworks";

/// The tables above it that are refused as an array of tables.
const NOT_ARRAYS: [&str; 2] = [
    "package.metadata.framebind",
    "package.metadata.framebind.apple",
];

/// The most characters of a framework's name.
const MAX_NAME_CHARS: usize = 64;

/// The most frameworks the crates of one app name, each counted once.
const MAX_FRAMEWORKS: usize = 64;

/// The frameworks `manifests` name, each once and in name order. A manifest that cannot be read, whose
/// table is not a list of framework names, or that takes the app past [`MAX_FRAMEWORKS`], stops the
/// build with its path.
pub(super) fn named_in(
    build: &Build<'_>,
    manifests: &BTreeSet<PathBuf>,
) -> Result<BTreeSet<String>, Failure> {
    let mut names = BTreeSet::new();
    for manifest in manifests {
        let bytes = build.system.read(manifest).map_err(|_| {
            Failure::step_failed(format!(
                "{} cannot be read; the build reads the frameworks a crate names there",
                manifest.display()
            ))
        })?;
        let text = String::from_utf8_lossy(&bytes);
        names.extend(names_of(&text).ok_or_else(|| refused(manifest))?);
        if names.len() > MAX_FRAMEWORKS {
            return Err(Failure::step_failed(format!(
                "{} takes the app past {MAX_FRAMEWORKS} Apple frameworks named by its crates; \
                 framebind links no more",
                manifest.display()
            )));
        }
    }
    Ok(names)
}

fn refused(manifest: &Path) -> Failure {
    Failure::step_failed(format!(
        "{} names the Apple frameworks its crate needs in a form framebind does not take; it reads \
         the table [package.metadata.framebind.apple] with frameworks = [\"Name\"], each name \
         letters and digits only and at most {MAX_NAME_CHARS} of them",
        manifest.display()
    ))
}

/// The frameworks one manifest names, none when it has no table; `None` for a table that is not
/// read or a name that is refused.
pub(super) fn names_of(manifest: &str) -> Option<Vec<String>> {
    let mut table = String::new();
    let mut rest = manifest;
    loop {
        rest = rest.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
        if rest.is_empty() {
            return Some(Vec::new());
        }
        let end = statement_end(rest)?;
        let (statement, after) = rest.split_at(end);
        rest = after;
        if statement.starts_with('#') {
            continue;
        }
        if let Some(header) = statement.strip_prefix('[') {
            let array = header.starts_with('[');
            table = dotted(header.trim_start_matches('[').split(']').next()?);
            if table == KEY || array && NOT_ARRAYS.contains(&table.as_str()) {
                return None;
            }
            continue;
        }
        let (key, value) = statement.split_once('=')?;
        let key = format!("{table}.{}", dotted(key));
        let key = key.trim_start_matches('.');
        if key == KEY {
            return names_in(value);
        }
        if holds_the_table(key, value) {
            return None;
        }
    }
}

/// Whether `value`, the value of a table above [`KEY`], is an inline table with the rest of
/// [`KEY`]'s parts in it.
fn holds_the_table(key: &str, value: &str) -> bool {
    KEY.strip_prefix(key)
        .and_then(|below| below.strip_prefix('.'))
        .is_some_and(|below| below.split('.').all(|part| value.contains(part)))
}

/// The length of the statement `text` starts with (a header, a key with its value, or a comment):
/// up to the end of the line on which no text, list or inline table is open. `None` when one never
/// closes.
fn statement_end(text: &str) -> Option<usize> {
    let mut open = 0_usize;
    let mut at = 0;
    while let Some(first) = text[at..].chars().next() {
        match first {
            '\n' if open == 0 => return Some(at),
            '#' => {
                at += text[at..].find('\n').unwrap_or(text.len() - at);
                continue;
            }
            '"' | '\'' => {
                at += quoted_len(&text[at..], first)?;
                continue;
            }
            '[' | '{' => open += 1,
            ']' | '}' => open = open.checked_sub(1)?,
            _ => {}
        }
        at += first.len_utf8();
    }
    (open == 0).then_some(at)
}

/// The length of the quoted text `text` starts with, its quotes (`quote`, or three of them for a
/// text of several lines) included; `None` when it never closes.
fn quoted_len(text: &str, quote: char) -> Option<usize> {
    let several = if quote == '"' { "\"\"\"" } else { "\'\'\'" };
    let mark = if text.starts_with(several) {
        several
    } else {
        &several[..1]
    };
    let mut at = mark.len();
    loop {
        let rest = &text[at..];
        if let Some(after) = rest.strip_prefix(mark) {
            // A text of several lines may end in one or two quotes of its own before its mark.
            let own = if mark == several {
                after
                    .chars()
                    .take(2)
                    .take_while(|next| *next == quote)
                    .count()
            } else {
                0
            };
            return Some(at + mark.len() + own);
        }
        let next = rest.chars().next()?;
        at += next.len_utf8();
        if next == '\\' && quote == '"' {
            at += text[at..].chars().next()?.len_utf8();
        }
    }
}

/// A dotted key without its quotes and spaces.
fn dotted(key: &str) -> String {
    key.chars()
        .filter(|character| !matches!(character, '"' | '\'' | ' ' | '\t'))
        .collect()
}

/// The names of the TOML list `text` starts with, over one line or several, comments passed over.
fn names_in(text: &str) -> Option<Vec<String>> {
    let mut names = Vec::new();
    let mut rest = text.trim_start().strip_prefix('[')?;
    let mut separated = true;
    loop {
        rest = rest.trim_start();
        let first = rest.chars().next()?;
        match first {
            ']' => return Some(names),
            '#' => rest = rest.split_once('\n')?.1,
            ',' if !separated => {
                separated = true;
                rest = &rest[1..];
            }
            '"' | '\'' if separated => {
                let (name, after) = rest[1..].split_once(first)?;
                if !is_framework(name) {
                    return None;
                }
                names.push(name.to_owned());
                separated = false;
                rest = after;
            }
            _ => return None,
        }
    }
}

fn is_framework(name: &str) -> bool {
    (1..=MAX_NAME_CHARS).contains(&name.len())
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
}
