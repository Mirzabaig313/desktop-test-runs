//! A reader of a plugin's `wire-vectors.txt`, the file every half of a plugin tests its wire
//! against. It is the Rust twin of `:host`'s Kotlin test fixture `WireVectors`.
//!
//! The file is UTF-8 with `\n` line ends. A line that starts with `#` is a comment and a blank
//! line is skipped; the comment line `# invalid` starts the second section. The parts of a line
//! are joined by exactly ` => `, and nothing inside a line is trimmed. [`sections`] reads the
//! three-part form: `name => fields => hex` in the valid section, `name => hex => reason` in the
//! invalid one. A file of another form reads its own lines and uses [`hex_bytes`].
//!
//! Hex is lower case, two digits a byte. In a field of the three-part form, `-` is an empty value,
//! and `{n}` after a byte (in [`hex_field`]) or a character (in [`text_field`]) stands for it n
//! times in all: `61{3}` is `616161`, `a{3}` is `aaa`.
//!
//! Every reader returns a [`VectorError`] for input it refuses, never a panic, so a test names
//! the line in its own failure.

use std::fmt;

/// The comment line that starts the invalid section.
const INVALID_SECTION: &str = "# invalid";

/// What joins the parts of a line.
const SEPARATOR: &str = " => ";

/// What joins the `key=value` pairs of a valid line's fields.
const PAIR_SEPARATOR: &str = " | ";

/// The value of a field that holds nothing.
const EMPTY: &str = "-";

/// The longest value a `{n}` may make, in bytes: 64 MiB, twice the largest file or body a
/// framework plugin carries (32 MiB). A larger count is refused, so a mistyped count fails
/// instead of asking for all the memory there is.
const MAX_EXPANDED_BYTES: usize = 64 * 1024 * 1024;

/// One line of the three-part form, borrowed from the file's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Vector<'a> {
    /// The first part: the message the line is about.
    pub name: &'a str,
    /// The whole line, for a test's failure message.
    pub line: &'a str,
    /// A valid line's middle part, what the message holds; empty on an invalid line.
    pub fields: &'a str,
    /// The message's bytes, as a hex field: a valid line's last part, an invalid line's middle.
    pub hex: &'a str,
    /// An invalid line's last part, why the message is refused; empty on a valid line.
    pub reason: &'a str,
}

/// Why a reader refused its input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum VectorError {
    /// A vector line of [`sections`] does not have exactly three parts.
    BadLine {
        /// The line's number in the file, counted from 1.
        line: usize,
    },
    /// The hex has an odd number of digits, so its last byte is half a byte.
    OddLength,
    /// The hex holds a character other than `0` to `9` and `a` to `f` (an upper-case digit
    /// included) where a digit belongs.
    NotLowerHex,
    /// A `{n}` has no byte or character before it, no closing `}`, a count that is not a whole
    /// number of at least 1, or a count that makes the value longer than 64 MiB.
    BadRepeat,
    /// A field of [`pairs`] has no `=`.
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

/// The valid lines and the invalid lines of a file of the three-part form, each in file order.
///
/// # Errors
///
/// [`VectorError::BadLine`] for the first vector line without exactly three parts.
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

/// The bytes of plain hex: lower-case digits, two a byte, and nothing else (no `-`, no `{n}`).
/// An empty text is no bytes.
///
/// # Errors
///
/// [`VectorError::NotLowerHex`] for a character that is not a lower-case digit,
/// [`VectorError::OddLength`] for an odd number of digits.
pub fn hex_bytes(hex: &str) -> Result<Vec<u8>, VectorError> {
    read_hex(hex, false)
}

/// The bytes of a hex field of the three-part form: `-` is none, and `{n}` after a byte stands
/// for that byte n times in all. Otherwise as [`hex_bytes`].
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

/// `bytes` as a hex field: lower-case digits, two a byte, and `-` for none. It writes no `{n}`.
pub fn hex_text(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return EMPTY.to_owned();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The text of a text field of the three-part form: `-` is empty, and `{n}` after a character
/// stands for that character n times in all.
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

/// The `key=value` pairs of a valid line's fields, joined by ` | `, in order. A value may hold
/// `=`: a pair is split at its first one.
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

/// The bytes `hex` gives, with `{n}` read only when `repeats` is set.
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

/// The value of one lower-case hex digit.
fn digit(byte: u8) -> Result<u8, VectorError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(VectorError::NotLowerHex),
    }
}

/// The count of a `{n}` whose `{` was just read from a text, and the text after its `}`.
fn repeat_count(rest: &str) -> Result<(usize, &str), VectorError> {
    let (count, after) = repeat_count_bytes(rest.as_bytes())?;
    // The `}` is ASCII, so the bytes after it start on a character boundary.
    let at = rest.len() - after.len();
    Ok((count, &rest[at..]))
}

/// The count of a `{n}` whose `{` was just read, and the bytes after its `}`.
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

/// The length of a value of `len` bytes once its last unit of `unit` bytes stands `count` times
/// in all, refused past `MAX_EXPANDED_BYTES`.
fn expanded_len(len: usize, unit: usize, count: usize) -> Result<usize, VectorError> {
    (count - 1)
        .checked_mul(unit)
        .and_then(|more| more.checked_add(len))
        .filter(|&total| total <= MAX_EXPANDED_BYTES)
        .ok_or(VectorError::BadRepeat)
}
