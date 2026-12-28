//! The binary message format of plugin channels, little-endian throughout.
//!
//! - `u8`, `u32`, `u64`, `i64` and `f64` (IEEE 754 bits) have a fixed width.
//! - `bool` is one byte, 0 or 1.
//! - `bytes` and `str` are a `u32` length and the data. `str` is UTF-8.
//! - A list is a `u32` count and the items.
//! - An option is one byte, 0 for none or 1 for some, and then the value.
//!
//! A message carries no types, so a reader has to read the fields in the order they were written.
//! The Kotlin side is tested with the same vectors, `plugins/codec-vectors.txt`.
//!
//! Input from the native side is not trusted. Decoding never panics, and each length is checked
//! against the bytes left before it is used. [`Reader::list_len`] refuses a count that the message
//! cannot hold, so that a forged one cannot make the caller allocate.

use std::fmt;

use super::bridge::wipe;

/// Why a message could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DecodeError {
    /// The message ends inside a value.
    Truncated,
    /// A `bool` that is not 0 or 1.
    BadBool,
    /// An option tag that is not 0 or 1.
    BadTag,
    /// A `str` that is not UTF-8.
    BadUtf8,
    /// A list count that is larger than the bytes left can hold.
    TooLong,
    /// Bytes are left after the last value.
    Trailing,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DecodeError::Truncated => "plugin message ends early",
            DecodeError::BadBool => "plugin message has a bool that is not 0 or 1",
            DecodeError::BadTag => "plugin message has an option tag that is not 0 or 1",
            DecodeError::BadUtf8 => "plugin message has a string that is not UTF-8",
            DecodeError::TooLong => "plugin message has a list longer than the message",
            DecodeError::Trailing => "plugin message has bytes after its last value",
        })
    }
}

impl std::error::Error for DecodeError {}

/// Builds a message. The methods chain: `w.u32(1).str("a")`. `Debug` never prints the bytes, and
/// prints the length only when the message is not sensitive.
pub struct Writer {
    buf: Vec<u8>,
    /// Wipe the buffer when it grows or drops.
    sensitive: bool,
}

impl Writer {
    /// An empty message.
    pub fn new() -> Writer {
        Writer {
            buf: Vec::new(),
            sensitive: false,
        }
    }

    /// An empty message for secrets. Its buffer is wiped when it grows and when it drops.
    pub fn sensitive() -> Writer {
        Writer {
            buf: Vec::new(),
            sensitive: true,
        }
    }

    /// Writes one byte.
    pub fn u8(&mut self, v: u8) -> &mut Writer {
        self.put(&[v])
    }

    /// Writes a `u32`.
    pub fn u32(&mut self, v: u32) -> &mut Writer {
        self.put(&v.to_le_bytes())
    }

    /// Writes a `u64`.
    pub fn u64(&mut self, v: u64) -> &mut Writer {
        self.put(&v.to_le_bytes())
    }

    /// Writes an `i64`.
    pub fn i64(&mut self, v: i64) -> &mut Writer {
        self.put(&v.to_le_bytes())
    }

    /// Writes the bits of an `f64`.
    pub fn f64(&mut self, v: f64) -> &mut Writer {
        self.put(&v.to_bits().to_le_bytes())
    }

    /// Writes one byte, 0 or 1.
    pub fn bool(&mut self, v: bool) -> &mut Writer {
        self.put(&[u8::from(v)])
    }

    /// Writes a `u32` length and the bytes.
    ///
    /// # Panics
    ///
    /// When `v` is longer than `u32::MAX` bytes.
    pub fn bytes(&mut self, v: &[u8]) -> &mut Writer {
        let len = u32::try_from(v.len()).expect("plugin message field over 4 GiB");
        // Room for both at once, so that a sensitive buffer is copied only once.
        self.reserve(4 + v.len());
        self.u32(len).put(v)
    }

    /// Writes a `u32` length and the UTF-8 bytes.
    ///
    /// # Panics
    ///
    /// When `v` is longer than `u32::MAX` bytes.
    pub fn str(&mut self, v: &str) -> &mut Writer {
        self.bytes(v.as_bytes())
    }

    /// Writes the count of a list. Write the `n` items after it.
    pub fn list_len(&mut self, n: u32) -> &mut Writer {
        self.u32(n)
    }

    /// Writes an option without a value.
    pub fn none(&mut self) -> &mut Writer {
        self.put(&[0])
    }

    /// Writes the tag of an option with a value. Write the value after it.
    pub fn some(&mut self) -> &mut Writer {
        self.put(&[1])
    }

    /// The message, for a [`Channel`](crate::plugin::Channel) call or
    /// [`HalfCall::reply`](crate::plugin::HalfCall::reply). A channel made with
    /// [`Channel::secret`](crate::plugin::Channel::secret) wipes it from there on.
    ///
    /// Until then nothing wipes the returned `Vec`, not even one from [`Writer::sensitive`]. Finish
    /// a secret message in the call that sends it, or keep it in a
    /// [`Zeroizing`](crate::plugin::Zeroizing).
    pub fn finish(mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }

    fn put(&mut self, data: &[u8]) -> &mut Writer {
        self.reserve(data.len());
        self.buf.extend_from_slice(data);
        self
    }

    /// Grows a sensitive buffer by hand, because `Vec` would free the old one without wiping it.
    fn reserve(&mut self, more: usize) {
        if self.sensitive && self.buf.capacity() - self.buf.len() < more {
            let need = self.buf.len() + more;
            let mut grown = Vec::with_capacity(need.max(self.buf.capacity() * 2).max(64));
            grown.extend_from_slice(&self.buf);
            wipe(&mut self.buf);
            self.buf = grown;
        }
    }
}

impl Default for Writer {
    fn default() -> Writer {
        Writer::new()
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if self.sensitive {
            wipe(&mut self.buf);
        }
    }
}

impl fmt::Debug for Writer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Writer");
        if self.sensitive {
            return s.field("sensitive", &true).finish_non_exhaustive();
        }
        s.field("len", &self.buf.len())
            .field("sensitive", &false)
            .finish()
    }
}

/// Reads a message field by field. A failed read leaves the reader where it was.
pub struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// Starts at the beginning of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, pos: 0 }
    }

    /// Reads one byte.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.array::<1>()?[0])
    }

    /// Reads a `u32`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        self.array().map(u32::from_le_bytes)
    }

    /// Reads a `u64`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn u64(&mut self) -> Result<u64, DecodeError> {
        self.array().map(u64::from_le_bytes)
    }

    /// Reads an `i64`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn i64(&mut self) -> Result<i64, DecodeError> {
        self.array().map(i64::from_le_bytes)
    }

    /// Reads an `f64`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn f64(&mut self) -> Result<f64, DecodeError> {
        self.array().map(|b| f64::from_bits(u64::from_le_bytes(b)))
    }

    /// Reads one byte, 0 or 1.
    ///
    /// # Errors
    ///
    /// [`DecodeError::BadBool`] for any other byte, and [`DecodeError::Truncated`] when the message
    /// ends first.
    pub fn bool(&mut self) -> Result<bool, DecodeError> {
        self.tag(DecodeError::BadBool)
    }

    /// Reads a `u32` length and that many bytes, borrowed from the message.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn bytes(&mut self) -> Result<&'a [u8], DecodeError> {
        let start = self.pos;
        let len = self.u32()?;
        let len = usize::try_from(len).map_err(|_| {
            self.pos = start;
            DecodeError::Truncated
        })?;
        match self.take(len) {
            Ok(data) => Ok(data),
            Err(e) => {
                self.pos = start;
                Err(e)
            }
        }
    }

    /// Reads a `u32` length and that many bytes of UTF-8, borrowed from the message.
    ///
    /// # Errors
    ///
    /// [`DecodeError::BadUtf8`] when the bytes are not UTF-8, and [`DecodeError::Truncated`] when
    /// the message ends first.
    pub fn str(&mut self) -> Result<&'a str, DecodeError> {
        let start = self.pos;
        let data = self.bytes()?;
        std::str::from_utf8(data).map_err(|_| {
            self.pos = start;
            DecodeError::BadUtf8
        })
    }

    /// Reads the count of a list and checks that `count * min_item_bytes` fits in what is left.
    ///
    /// `min_item_bytes` is the smallest encoded size of an item, for example 1 for a `u8`, a `bool`
    /// or an option and 4 for `bytes` or a `str`. With 0 nothing is checked, and a forged count can
    /// make the caller allocate.
    ///
    /// # Errors
    ///
    /// [`DecodeError::TooLong`] for a count that does not fit, and [`DecodeError::Truncated`] when
    /// the message ends inside the count.
    pub fn list_len(&mut self, min_item_bytes: usize) -> Result<u32, DecodeError> {
        let start = self.pos;
        let count = self.u32()?;
        let left = self.bytes.len() - self.pos;
        // `None` when the product overflows, which is longer than any message.
        let need = usize::try_from(count)
            .ok()
            .and_then(|count| count.checked_mul(min_item_bytes));
        match need {
            Some(need) if need <= left => Ok(count),
            _ => {
                self.pos = start;
                Err(DecodeError::TooLong)
            }
        }
    }

    /// Reads the tag of an option: whether a value follows.
    ///
    /// # Errors
    ///
    /// [`DecodeError::BadTag`] when the tag is not 0 or 1, and [`DecodeError::Truncated`] when the
    /// message ends first.
    pub fn option(&mut self) -> Result<bool, DecodeError> {
        self.tag(DecodeError::BadTag)
    }

    /// Checks that the whole message was read.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Trailing`] when bytes are left.
    pub fn finish(self) -> Result<(), DecodeError> {
        if self.pos == self.bytes.len() {
            Ok(())
        } else {
            Err(DecodeError::Trailing)
        }
    }

    /// Reads a byte that must be 0 or 1. Any other is `bad`.
    fn tag(&mut self, bad: DecodeError) -> Result<bool, DecodeError> {
        match self.bytes.get(self.pos) {
            None => Err(DecodeError::Truncated),
            Some(0) => {
                self.pos += 1;
                Ok(false)
            }
            Some(1) => {
                self.pos += 1;
                Ok(true)
            }
            Some(_) => Err(bad),
        }
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DecodeError> {
        let data = self.take(N)?;
        let mut out = [0; N];
        out.copy_from_slice(data);
        Ok(out)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let left = self.bytes.len() - self.pos;
        if n > left {
            return Err(DecodeError::Truncated);
        }
        let data = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(data)
    }
}

/// Leaves out the bytes, which can be a secret.
impl fmt::Debug for Reader<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reader")
            .field("pos", &self.pos)
            .field("len", &self.bytes.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
