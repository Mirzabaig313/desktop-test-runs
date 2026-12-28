//! The system frameworks the app's crates need.
//!
//! `#[link(kind = "framework")]` in a Rust crate does not reach the link that `swiftc` makes, so a
//! crate names its frameworks in its `Cargo.toml`:
//!
//! ```toml
//! [package.metadata.framebind.apple]
//! frameworks = ["Network"]
//! ```
//!
//! Only crates cargo built for the Apple crate count. `cargo metadata` would list those of every
//! platform.
//!
//! There is no TOML parser here. A manifest is read statement by statement, so a table inside a
//! string is not taken for one. Headers and dotted keys are understood, and an inline table with
//! the names is refused. The names come from dependencies and are checked before they reach a
//! command line.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::steps::Build;
use crate::exit::Failure;

/// Where a crate names its frameworks, as one dotted key.
const KEY: &str = "package.metadata.framebind.apple.frameworks";

/// Refused as arrays of tables.
const NOT_ARRAYS: [&str; 2] = [
    "package.metadata.framebind",
    "package.metadata.framebind.apple",
];

/// The longest name of a framework.
const MAX_NAME_CHARS: usize = 64;

/// The most frameworks for one app.
const MAX_FRAMEWORKS: usize = 64;

/// The frameworks that `manifests` name. Any manifest that cannot be read or is refused stops the
/// build.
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

/// The frameworks one manifest names. `None` when they are written in a form that is not read.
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

/// Whether `value` is an inline table that holds the names.
fn holds_the_table(key: &str, value: &str) -> bool {
    KEY.strip_prefix(key)
        .and_then(|below| below.strip_prefix('.'))
        .is_some_and(|below| below.split('.').all(|part| value.contains(part)))
}

/// The length of the first statement: a header, a comment, or a key with its value. It ends with
/// the line on which no string, list or inline table is open.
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

/// The length of the string `text` starts with, with its quotes.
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
            // A multi-line string may end in one or two quotes of its own.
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

/// A dotted key without quotes and spaces.
fn dotted(key: &str) -> String {
    key.chars()
        .filter(|character| !matches!(character, '"' | '\'' | ' ' | '\t'))
        .collect()
}

/// The names in the TOML list `text` starts with.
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
