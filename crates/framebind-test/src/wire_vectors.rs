//! A reader for a plugin's `wire-vectors.txt`, a file of example messages that every half of a
//! plugin tests its encoding against.
//!
//! Each line has three parts joined by ` => `. A valid line is `name => fields => hex`. After the
//! comment line `# invalid`, each line is `name => hex => reason`. Other lines that start with `#`
//! and blank lines are skipped. Nothing is trimmed.
//!
//! Hex is lower case. In a field `-` is an empty value, and `{n}` repeats the byte or character
//! before it to n in all: `61{3}` is `616161` and `a{3}` is `aaa`.
//!
//! For a file with other parts, split the lines yourself and use [`hex_bytes`].

use std::fmt;

const INVALID_SECTION: &str = "# invalid";

const SEPARATOR: &str = " => ";

const PAIR_SEPARATOR: &str = " | ";

const EMPTY: &str = "-";

/// The longest value a `{n}` may make, so a mistyped count fails instead of filling the memory.
/// Twice the 32 MiB that is the largest message of a framework plugin.
const MAX_EXPANDED_BYTES: usize = 64 * 1024 * 1024;

/// One line of the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Vector<'a> {
    /// The name of the message.
    pub name: &'a str,
    /// The whole line, for a failure message.
    pub line: &'a str,
    /// What the message holds, on a valid line. Empty on an invalid one.
    pub fields: &'a str,
    /// The message's bytes, as a hex field.
    pub hex: &'a str,
    /// Why the message is refused, on an invalid line. Empty on a valid one.
    pub reason: &'a str,
}

/// Why a reader refused its input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VectorError {
    /// A line does not have exactly three parts.
    BadLine {
        /// The line's number in the file, from 1.
        line: usize,
    },
    /// The hex has an odd number of digits.
    OddLength,
    /// The hex holds a character other than `0` to `9` and `a` to `f`.
    NotLowerHex,
    /// A `{n}` has nothing before it, no closing `}`, a count that is not a whole number of at
    /// least 1, or a count that makes the value longer than 64 MiB.
    BadRepeat,
    /// A field has no `=`.
    NotAPair,
}

impl fmt::Display for VectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            VectorError::BadLine { .. } => "a vector line does not have three parts",
            VectorError::OddLength => "the hex has an odd number of digits",
            VectorError::NotLowerHex => "the hex holds a character that is not a lower-case digit",
            VectorError::BadRepeat => "a repeat count is malformed or too large",
            VectorError::NotAPair => "a field is not a key=value pair",
        })
    }
}

impl std::error::Error for VectorError {}

/// The valid and the invalid lines of a file, each in file order.
///
/// # Errors
///
/// [`VectorError::BadLine`] for the first line without exactly three parts.
pub fn sections(text: &str) -> Result<(Vec<Vector<'_>>, Vec<Vector<'_>>), VectorError> {
    let (mut valid, mut invalid) = (Vec::new(), Vec::new());
    let mut in_invalid = false;
    for (index, line) in text.lines().enumerate() {
        if line == INVALID_SECTION {
            in_invalid = true;
            continue;
        }
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(SEPARATOR).collect();
        let [name, middle, last] = parts[..] else {
            return Err(VectorError::BadLine { line: index + 1 });
        };
        if in_invalid {
            invalid.push(Vector {
                name,
                line,
                fields: "",
                hex: middle,
                reason: last,
            });
        } else {
            valid.push(Vector {
                name,
                line,
                fields: middle,
                hex: last,
                reason: "",
            });
        }
    }
    Ok((valid, invalid))
}

/// The bytes of plain hex, without `-` or `{n}`.
///
/// # Errors
///
/// [`VectorError::NotLowerHex`] for a character that is not a lower-case digit,
/// [`VectorError::OddLength`] for an odd number of digits.
pub fn hex_bytes(hex: &str) -> Result<Vec<u8>, VectorError> {
    read_hex(hex, false)
}

/// The bytes of a hex field: [`hex_bytes`] that also reads `-` and `{n}`.
///
/// # Errors
///
/// As [`hex_bytes`], and [`VectorError::BadRepeat`] for a malformed or too large `{n}`.
pub fn hex_field(value: &str) -> Result<Vec<u8>, VectorError> {
    if value == EMPTY {
        return Ok(Vec::new());
    }
    read_hex(value, true)
}

/// `bytes` as a hex field, `-` for none. It writes no `{n}`.
pub fn hex_text(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return EMPTY.to_owned();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The text of a text field, with `-` and `{n}` read.
///
/// # Errors
///
/// [`VectorError::BadRepeat`] for a malformed or too large `{n}`.
pub fn text_field(value: &str) -> Result<String, VectorError> {
    if value == EMPTY {
        return Ok(String::new());
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(unit) = rest.chars().next() {
        rest = &rest[unit.len_utf8()..];
        if unit != '{' {
            out.push(unit);
            continue;
        }
        let (count, after) = repeat_count(rest)?;
        let last = out.chars().next_back().ok_or(VectorError::BadRepeat)?;
        let total = expanded_len(out.len(), last.len_utf8(), count)?;
        out.reserve(total - out.len());
        for _ in 1..count {
            out.push(last);
        }
        rest = after;
    }
    Ok(out)
}

/// The `key=value` pairs of a valid line's fields, which are joined by ` | `. A value may hold `=`:
/// the first one splits the pair.
///
/// # Errors
///
/// [`VectorError::NotAPair`] for a field without `=`, `-` included.
pub fn pairs(fields: &str) -> Result<Vec<(&str, &str)>, VectorError> {
    fields
        .split(PAIR_SEPARATOR)
        .map(|pair| pair.split_once('=').ok_or(VectorError::NotAPair))
        .collect()
}

fn read_hex(hex: &str, repeats: bool) -> Result<Vec<u8>, VectorError> {
    let mut out = Vec::with_capacity(hex.len() / 2);
    let mut rest = hex.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if repeats && first == b'{' {
            let (count, after) = repeat_count_bytes(tail)?;
            let last = *out.last().ok_or(VectorError::BadRepeat)?;
            let total = expanded_len(out.len(), 1, count)?;
            out.resize(total, last);
            rest = after;
            continue;
        }
        let high = digit(first)?;
        let Some((&second, after)) = tail.split_first() else {
            return Err(VectorError::OddLength);
        };
        out.push(high << 4 | digit(second)?);
        rest = after;
    }
    Ok(out)
}

fn digit(byte: u8) -> Result<u8, VectorError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(VectorError::NotLowerHex),
    }
}

/// The count of a `{n}` and the text after it. `rest` starts after the `{`.
fn repeat_count(rest: &str) -> Result<(usize, &str), VectorError> {
    let (count, after) = repeat_count_bytes(rest.as_bytes())?;
    // `}` is ASCII, so this is a character boundary.
    let at = rest.len() - after.len();
    Ok((count, &rest[at..]))
}

/// The count of a `{n}` and the bytes after it. `rest` starts after the `{`.
fn repeat_count_bytes(rest: &[u8]) -> Result<(usize, &[u8]), VectorError> {
    let close = rest
        .iter()
        .position(|&byte| byte == b'}')
        .ok_or(VectorError::BadRepeat)?;
    let digits = &rest[..close];
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return Err(VectorError::BadRepeat);
    }
    let count = std::str::from_utf8(digits)
        .ok()
        .and_then(|text| text.parse::<usize>().ok())
        .filter(|&count| count >= 1)
        .ok_or(VectorError::BadRepeat)?;
    Ok((count, &rest[close + 1..]))
}

/// The length of a value of `len` bytes after its last `unit` bytes are repeated to `count` in all.
fn expanded_len(len: usize, unit: usize, count: usize) -> Result<usize, VectorError> {
    (count - 1)
        .checked_mul(unit)
        .and_then(|more| more.checked_add(len))
        .filter(|&total| total <= MAX_EXPANDED_BYTES)
        .ok_or(VectorError::BadRepeat)
}
