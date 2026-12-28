//! Reads properties files by the rules of `java.util.Properties.load`, as the Gradle plugin does.
//!
//! Two things are refused that Java takes: a value continued on the next line, and a `\u` escape
//! that leaves a lone surrogate, which a Rust string cannot hold.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LineProblem {
    /// It ends in an odd number of backslashes, so the next line continues it.
    Continued,
    /// A `\u` without four hex digits, or one that leaves a lone surrogate.
    MalformedUnicodeEscape,
}

/// Lines count from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineError {
    pub(crate) line: usize,
    pub(crate) problem: LineProblem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    key: String,
    value: String,
    line: usize,
    key_has_backslash: bool,
    value_has_backslash: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Properties {
    entries: Vec<Entry>,
}

impl Properties {
    /// The last value of `key`, as in Java.
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.key == key)
            .map(|entry| entry.value.as_str())
    }

    /// Key, value and line of each entry, in the file's order.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&str, &str, usize)> {
        self.entries
            .iter()
            .map(|entry| (entry.key.as_str(), entry.value.as_str(), entry.line))
    }

    /// The first key given twice, as the lines of its first and second entry.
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

    /// The first line with a backslash in its key.
    pub(crate) fn escaped_key_line(&self) -> Option<usize> {
        self.entries
            .iter()
            .find(|entry| entry.key_has_backslash)
            .map(|entry| entry.line)
    }

    /// The first line with a backslash in its value.
    pub(crate) fn escaped_value_line(&self) -> Option<usize> {
        self.entries
            .iter()
            .find(|entry| entry.value_has_backslash)
            .map(|entry| entry.line)
    }
}

/// Fails at the first line that is refused.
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

/// Blanks as `Properties` counts them.
fn is_blank(character: char) -> bool {
    matches!(character, ' ' | '\t' | '\u{c}')
}

fn ends_in_odd_backslashes(line: &str) -> bool {
    let run = line.bytes().rev().take_while(|byte| *byte == b'\\').count();
    run % 2 == 1
}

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

/// Decodes the escapes. `None` for a malformed `\u` escape or a lone surrogate.
fn unescape(raw: &str) -> Option<String> {
    let mut units: Vec<u16> = Vec::with_capacity(raw.len());
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            push_char(&mut units, character);
            continue;
        }
        // There is a next character: a line that ends in an odd number of backslashes was refused.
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

/// The four hex digits of a `\u` escape.
fn hex_unit(characters: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut unit = 0_u16;
    for _ in 0..4 {
        let digit = characters.next().filter(char::is_ascii_hexdigit)?;
        let value = u16::try_from(digit.to_digit(16)?).ok()?;
        unit = unit * 16 + value;
    }
    Some(unit)
}
