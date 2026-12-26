//! A reader of Java properties text with `java.util.Properties.load`'s rules, so the tool and
//! the Gradle plugin (whose manifest reader is `Properties`) read one file the same way.
//!
//! Lines end at `\r\n`, `\r` or `\n`. Leading blanks (space, tab, form feed) are skipped; a line
//! that is then empty, or starts with `#` or `!`, holds no key. The key runs to the first
//! unescaped `=`, `:` or blank; blanks, then one `=` or `:`, then blanks follow; the rest is the
//! value, trailing blanks kept. In keys and values `\t`, `\n`, `\r`, `\f` and `\uXXXX` are
//! decoded and a backslash before any other character is dropped (`\:`, `\=`, `\\`, `\ `).
//!
//! Two departures, both refusals: a line that `Properties` would join with the next (it ends in
//! an odd run of backslashes) is refused, and a `\u` escape that leaves a lone UTF-16
//! surrogate, which a Rust string cannot hold, is refused as malformed. A repeated key keeps its
//! last value, as `Properties` does; the manifest reader refuses one on top.

use std::collections::HashMap;

/// Why a line was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineProblem {
    /// It ends in an odd run of backslashes: a value continued on the next line.
    Continued,
    /// A `\u` not followed by four ASCII hex digits, or one that leaves a lone surrogate.
    MalformedUnicodeEscape,
}

/// A refused line: its number, from 1, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineError {
    pub(crate) line: usize,
    pub(crate) problem: LineProblem,
}

/// One `key = value` line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    key: String,
    value: String,
    line: usize,
    key_has_backslash: bool,
    value_has_backslash: bool,
}

/// The entries of a properties text, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Properties {
    entries: Vec<Entry>,
}

impl Properties {
    /// The last value of `key`.
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map(|entry| entry.value.as_str())
    }

    /// Each entry as its key, its value and its line, in the file's order.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&str, &str, usize)> {
        self.entries
            .iter()
            .map(|entry| (entry.key.as_str(), entry.value.as_str(), entry.line))
    }

    /// The first key given twice: the lines of its first and second entry.
    pub(crate) fn repeated_key(&self) -> Option<(usize, usize)> {
        let mut first_line: HashMap<&str, usize> = HashMap::new();
        for entry in &self.entries {
            if let Some(first) = first_line.get(entry.key.as_str()) {
                return Some((*first, entry.line));
            }
            first_line.insert(&entry.key, entry.line);
        }
        None
    }

    /// The first line whose key, as written, holds a backslash.
    pub(crate) fn escaped_key_line(&self) -> Option<usize> {
        self.entries
            .iter()
            .find(|entry| entry.key_has_backslash)
            .map(|entry| entry.line)
    }

    /// The first line whose value, as written, holds a backslash.
    pub(crate) fn escaped_value_line(&self) -> Option<usize> {
        self.entries
            .iter()
            .find(|entry| entry.value_has_backslash)
            .map(|entry| entry.line)
    }
}

/// Reads `text`, refusing the first line `Properties` would continue or could not decode.
pub(crate) fn parse(text: &str) -> Result<Properties, LineError> {
    let mut entries = Vec::new();
    for (index, raw) in split_lines(text).into_iter().enumerate() {
        let line = index + 1;
        let refuse = |problem| LineError { line, problem };
        let content = raw.trim_start_matches(is_blank);
        if content.is_empty() || content.starts_with(['#', '!']) {
            continue;
        }
        if ends_in_odd_backslashes(content) {
            return Err(refuse(LineProblem::Continued));
        }
        let (raw_key, raw_value) = split_key(content);
        let key = unescape(raw_key).ok_or_else(|| refuse(LineProblem::MalformedUnicodeEscape))?;
        let value =
            unescape(raw_value).ok_or_else(|| refuse(LineProblem::MalformedUnicodeEscape))?;
        entries.push(Entry {
            key,
            value,
            line,
            key_has_backslash: raw_key.contains('\\'),
            value_has_backslash: raw_value.contains('\\'),
        });
    }
    Ok(Properties { entries })
}

/// The lines of `text`, split at `\r\n`, `\r` and `\n`.
fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = text;
    while let Some(end) = rest.find(['\r', '\n']) {
        lines.push(&rest[..end]);
        let skip = if rest[end..].starts_with("\r\n") {
            2
        } else {
            1
        };
        rest = &rest[end + skip..];
    }
    if !rest.is_empty() {
        lines.push(rest);
    }
    lines
}

/// White space as `Properties` counts it: space, tab and form feed.
fn is_blank(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\u{c}')
}

fn ends_in_odd_backslashes(line: &str) -> bool {
    let run = line.bytes().rev().take_while(|byte| *byte == b'\\').count();
    run % 2 == 1
}

/// The raw key and the raw value of a line whose leading blanks are gone.
fn split_key(line: &str) -> (&str, &str) {
    let mut escaped = false;
    let mut key_end = line.len();
    for (at, character) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character == '=' || character == ':' || is_blank(character) {
            key_end = at;
            break;
        }
    }
    let rest = line[key_end..].trim_start_matches(is_blank);
    let rest = rest
        .strip_prefix(['=', ':'])
        .map_or(rest, |after| after.trim_start_matches(is_blank));
    (&line[..key_end], rest)
}

/// `raw` with its escapes decoded; none for a malformed `\u` escape or a lone surrogate.
fn unescape(raw: &str) -> Option<String> {
    let mut units: Vec<u16> = Vec::with_capacity(raw.len());
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            push_char(&mut units, character);
            continue;
        }
        // A backslash is never the last character: an odd run at the end was refused.
        let escaped = characters.next()?;
        match escaped {
            't' => units.push(u16::from(b'\t')),
            'n' => units.push(u16::from(b'\n')),
            'r' => units.push(u16::from(b'\r')),
            'f' => units.push(0x0c),
            'u' => units.push(hex_unit(&mut characters)?),
            other => push_char(&mut units, other),
        }
    }
    String::from_utf16(&units).ok()
}

fn push_char(units: &mut Vec<u16>, character: char) {
    let mut buffer = [0_u16; 2];
    units.extend_from_slice(character.encode_utf16(&mut buffer));
}

/// The four ASCII hex digits of a `\u` escape as one UTF-16 unit.
fn hex_unit(characters: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut unit = 0_u16;
    for _ in 0..4 {
        let digit = characters.next().filter(char::is_ascii_hexdigit)?;
        let value = u16::try_from(digit.to_digit(16)?).ok()?;
        unit = unit * 16 + value;
    }
    Some(unit)
}
