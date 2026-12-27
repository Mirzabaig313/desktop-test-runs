//! The bytes of a settings file, version 1: the writer and the strict reader.
//!
//! | Part | Bytes | Content |
//! | --- | --- | --- |
//! | marker | 3 | `46 42 53`, the letters `FBS` |
//! | version | 1 | `01` |
//! | count | 2 | the number of entries, at most [`MAX_SETTINGS`] |
//! | each entry | 1 | the length `K` of its key, 1 to 64 |
//! | | `K` | the key, of `a-z0-9._-`, starting with no dot |
//! | | 1 | the type: `01` bool, `02` `i64`, `03` `f64`, `04` text |
//! | | 2 | the value's length `V` |
//! | | `V` | the value |
//!
//! Numbers have the lowest byte first. A bool is one byte, `00` or `01`; an `i64` is 8 bytes in
//! two's complement; an `f64` is the 8 bytes of a finite IEEE 754 number; a text is UTF-8 of at
//! most [`MAX_SETTING_TEXT_BYTES`]. The keys are in rising byte order, none twice, and the file
//! ends with its last entry. So one set of settings has one file, and a file that is read is
//! written back as the same bytes. The file has no checksum: a save is whole or absent, since it
//! is a rename.
//!
//! # What the reader says of a file it refuses
//!
//! A file with no marker, or with version 0, is damaged ([`SettingsError::Corrupt`]). A file with
//! the marker and a version above 1 is another version's ([`SettingsError::UnknownVersion`]),
//! whatever its size and its other bytes are. Every other fault is damage, and so is a file of
//! version 1 with more than [`MAX_SETTINGS_FILE_BYTES`].
//!
//! # How the format grows
//!
//! The marker and the place of the version byte are the same in every version. The four types and
//! the four limits (the key's length, the text's length, the number of entries, the size of the
//! file) belong to version 1: its readers refuse everything else. So a new type or a higher limit
//! needs a new version byte. A writer uses the lowest version that holds the content, so an older
//! app reads the file for as long as it can.
//!
//! `file-vectors.txt` holds example files, read by the tests and by the fuzz target's seed script.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use crate::SettingsError;
use crate::names::is_key;

/// The most settings one file holds. A new key past it is refused with [`SettingsError::Full`].
pub const MAX_SETTINGS: usize = 512;

/// The longest text of one setting, in UTF-8 bytes. A longer one is refused with
/// [`SettingsError::TooLarge`].
pub const MAX_SETTING_TEXT_BYTES: usize = 4_096;

/// The largest settings file, in bytes. A change that would make a larger one is refused with
/// [`SettingsError::Full`]. A larger file is refused with [`SettingsError::Corrupt`] and read no
/// further than one byte past this size.
pub const MAX_SETTINGS_FILE_BYTES: usize = 65_536;

/// What every settings file starts with, whatever its version.
const MARKER: &[u8; 3] = b"FBS";
const VERSION: u8 = 1;
const BOOL: u8 = 1;
const I64: u8 = 2;
const F64: u8 = 3;
const TEXT: u8 = 4;

/// The marker, the version byte and the count.
const HEADER_BYTES: usize = MARKER.len() + 3;
/// An entry's bytes beside its key and its value: the key's length, the type, the value's length.
const ENTRY_FRAME_BYTES: usize = 4;

/// One setting's value. It has no `Debug`: a value is the user's and is never printed.
#[derive(Clone)]
pub(crate) enum Value {
    Bool(bool),
    I64(i64),
    F64(f64),
    Text(String),
}

/// Whether two values are the same bytes in a file. So `0.0` and `-0.0` differ.
impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Bool(one), Value::Bool(two)) => one == two,
            (Value::I64(one), Value::I64(two)) => one == two,
            (Value::F64(one), Value::F64(two)) => one.to_bits() == two.to_bits(),
            (Value::Text(one), Value::Text(two)) => one == two,
            _ => false,
        }
    }
}

impl Value {
    fn len(&self) -> usize {
        match self {
            Value::Bool(_) => 1,
            Value::I64(_) | Value::F64(_) => 8,
            Value::Text(text) => text.len(),
        }
    }

    /// Refuses a value that no file holds.
    fn check(&self) -> Result<(), SettingsError> {
        match self {
            Value::F64(number) if !number.is_finite() => Err(SettingsError::NotFinite),
            Value::Text(text) if text.len() > MAX_SETTING_TEXT_BYTES => {
                Err(SettingsError::TooLarge)
            }
            _ => Ok(()),
        }
    }
}

/// The settings of one file, in the order of their keys. Every way in checks what it adds, so
/// [`Entries::encode`] always gives a file that [`Entries::decode`] reads.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Entries(BTreeMap<String, Value>);

impl Entries {
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    /// Sets `key` to `value` and says whether that changed anything. A refusal changes nothing.
    pub(crate) fn set(&mut self, key: &str, value: Value) -> Result<bool, SettingsError> {
        if !is_key(key) {
            return Err(SettingsError::BadKey);
        }
        value.check()?;
        let old = self.0.get(key);
        if old == Some(&value) {
            return Ok(false);
        }
        if old.is_none() && self.0.len() >= MAX_SETTINGS {
            return Err(SettingsError::Full);
        }
        let freed = old.map_or(0, |old| entry_len(key, old));
        if self.file_len() - freed + entry_len(key, &value) > MAX_SETTINGS_FILE_BYTES {
            return Err(SettingsError::Full);
        }
        self.0.insert(key.to_owned(), value);
        Ok(true)
    }

    /// Removes `key` and says whether it was there.
    pub(crate) fn remove(&mut self, key: &str) -> Result<bool, SettingsError> {
        if !is_key(key) {
            return Err(SettingsError::BadKey);
        }
        Ok(self.0.remove(key).is_some())
    }

    /// Removes every entry and says whether there was one.
    pub(crate) fn clear(&mut self) -> bool {
        let had_entries = !self.0.is_empty();
        self.0.clear();
        had_entries
    }

    fn file_len(&self) -> usize {
        let entries = self.0.iter().map(|(key, value)| entry_len(key, value));
        HEADER_BYTES + entries.sum::<usize>()
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.file_len());
        bytes.extend_from_slice(MARKER);
        bytes.push(VERSION);
        push_u16(&mut bytes, self.0.len());
        for (key, value) in &self.0 {
            // A key is at most 64 bytes long (`set` and `decode` check it).
            bytes.push(key.len() as u8);
            bytes.extend_from_slice(key.as_bytes());
            bytes.push(match value {
                Value::Bool(_) => BOOL,
                Value::I64(_) => I64,
                Value::F64(_) => F64,
                Value::Text(_) => TEXT,
            });
            push_u16(&mut bytes, value.len());
            match value {
                Value::Bool(on) => bytes.push(u8::from(*on)),
                Value::I64(number) => bytes.extend_from_slice(&number.to_le_bytes()),
                Value::F64(number) => bytes.extend_from_slice(&number.to_le_bytes()),
                Value::Text(text) => bytes.extend_from_slice(text.as_bytes()),
            }
        }
        bytes
    }

    /// Reads a whole file, or refuses it whole.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Entries, SettingsError> {
        let mut reader = Reader(bytes);
        if reader.array()? != *MARKER {
            return Err(SettingsError::Corrupt);
        }
        match reader.byte()? {
            0 => return Err(SettingsError::Corrupt),
            VERSION => {}
            // Before the size: a later version may hold more.
            _ => return Err(SettingsError::UnknownVersion),
        }
        if bytes.len() > MAX_SETTINGS_FILE_BYTES {
            return Err(SettingsError::Corrupt);
        }
        let count = reader.length()?;
        if count > MAX_SETTINGS {
            return Err(SettingsError::Corrupt);
        }
        let mut entries = BTreeMap::new();
        for _ in 0..count {
            let (key, value) = reader.entry()?;
            // One comparison for the order and for a key that comes twice.
            if entries
                .last_key_value()
                .is_some_and(|(last, _)| *last >= key)
            {
                return Err(SettingsError::Corrupt);
            }
            entries.insert(key, value);
        }
        if !reader.0.is_empty() {
            return Err(SettingsError::Corrupt);
        }
        Ok(Entries(entries))
    }
}

fn entry_len(key: &str, value: &Value) -> usize {
    ENTRY_FRAME_BYTES + key.len() + value.len()
}

/// Appends a count or a length. Both are far under `u16::MAX` by the limits above.
fn push_u16(bytes: &mut Vec<u8>, number: usize) {
    bytes.extend_from_slice(&(number as u16).to_le_bytes());
}

/// The bytes that are left to read. Every read that does not fit is [`SettingsError::Corrupt`].
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], SettingsError> {
        let (taken, rest) = self.0.split_at_checked(len).ok_or(SettingsError::Corrupt)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], SettingsError> {
        let (taken, rest) = self.0.split_first_chunk().ok_or(SettingsError::Corrupt)?;
        self.0 = rest;
        Ok(*taken)
    }

    fn byte(&mut self) -> Result<u8, SettingsError> {
        self.array::<1>().map(|[byte]| byte)
    }

    fn length(&mut self) -> Result<usize, SettingsError> {
        self.array()
            .map(|bytes| usize::from(u16::from_le_bytes(bytes)))
    }

    fn text(&mut self, len: usize) -> Result<String, SettingsError> {
        let text = std::str::from_utf8(self.take(len)?).map_err(|_| SettingsError::Corrupt)?;
        Ok(text.to_owned())
    }

    fn entry(&mut self) -> Result<(String, Value), SettingsError> {
        let key_len = usize::from(self.byte()?);
        let key = self.text(key_len)?;
        if !is_key(&key) {
            return Err(SettingsError::Corrupt);
        }
        let kind = self.byte()?;
        let value = match (kind, self.length()?) {
            (BOOL, 1) => match self.byte()? {
                0 => Value::Bool(false),
                1 => Value::Bool(true),
                _ => return Err(SettingsError::Corrupt),
            },
            (I64, 8) => Value::I64(i64::from_le_bytes(self.array()?)),
            (F64, 8) => Value::F64(f64::from_le_bytes(self.array()?)),
            (TEXT, len) => Value::Text(self.text(len)?),
            _ => return Err(SettingsError::Corrupt),
        };
        // A value the writer refuses is damage in a file, whatever the writer calls it.
        value.check().map_err(|_| SettingsError::Corrupt)?;
        Ok((key, value))
    }
}
