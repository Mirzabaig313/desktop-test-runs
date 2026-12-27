//! The plugin message codec: a small binary format both sides of a plugin channel speak.
//!
//! Wire layout, little-endian throughout:
//! - `u8`, `u32`, `u64`, `i64` and `f64` (IEEE 754 bits) are fixed width;
//! - `bool` is one byte, 0 or 1; any other byte is [`DecodeError::BadBool`];
//! - `bytes` and `str` are a `u32` length, then the data; `str` is UTF-8;
//! - a list is a `u32` count, then the items;
//! - an option is one byte, 0 (none) or 1 (some, the value follows); any other byte is
//!   [`DecodeError::BadTag`].
//!
//! The message carries no types: a reader reads the fields in the order the writer wrote them.
//! The Kotlin twin is tested against the same vectors, `plugins/codec-vectors.txt`.
//!
//! Native input is hostile: decoding never panics and never trusts a length. A length is
//! checked against the bytes left before anything is sliced, and a list count against the
//! smallest size its items can have, so a forged count cannot make the caller allocate.

use std::fmt;

use zeroize::Zeroize;

/// Why a message could not be decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DecodeError {
    /// The message ends inside a value.
    Truncated,
    /// A `bool` byte other than 0 or 1.
    BadBool,
    /// An option tag other than 0 or 1.
    BadTag,
    /// A `str` that is not valid UTF-8.
    BadUtf8,
    /// A list count larger than the bytes left could hold.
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

/// Builds one message. The write methods chain: `w.u32(1).str("a")`. `Debug` never shows the
/// bytes, and shows the length only of a message that is not sensitive.
pub struct Writer {
    buf: Vec<u8>,
    /// Zeroize every copy of the buffer this writer lets go of.
    sensitive: bool,
}

impl Writer {
    /// An empty, non-sensitive message.
    pub fn new() -> Writer {
        Writer {
            buf: Vec::new(),
            sensitive: false,
        }
    }

    /// The buffer is zeroized on drop and when it regrows.
    pub fn sensitive() -> Writer {
        Writer {
            buf: Vec::new(),
            sensitive: true,
        }
    }

    /// One byte.
    pub fn u8(&mut self, v: u8) -> &mut Writer {
        self.put(&[v])
    }

    /// A `u32`, little-endian.
    pub fn u32(&mut self, v: u32) -> &mut Writer {
        self.put(&v.to_le_bytes())
    }

    /// A `u64`, little-endian.
    pub fn u64(&mut self, v: u64) -> &mut Writer {
        self.put(&v.to_le_bytes())
    }

    /// An `i64`, little-endian.
    pub fn i64(&mut self, v: i64) -> &mut Writer {
        self.put(&v.to_le_bytes())
    }

    /// An `f64`'s bits, little-endian.
    pub fn f64(&mut self, v: f64) -> &mut Writer {
        self.put(&v.to_bits().to_le_bytes())
    }

    /// One byte, 0 or 1.
    pub fn bool(&mut self, v: bool) -> &mut Writer {
        self.put(&[u8::from(v)])
    }

    /// A `u32` length, then the bytes.
    ///
    /// # Panics
    /// When `v` is longer than `u32::MAX` bytes; a message that size breaks any limit.
    pub fn bytes(&mut self, v: &[u8]) -> &mut Writer {
        let len = u32::try_from(v.len()).expect("plugin message field over 4 GiB");
        // One regrowth for the length and the data, so a sensitive buffer is copied once.
        self.reserve(4 + v.len());
        self.u32(len).put(v)
    }

    /// A `u32` length, then the UTF-8 bytes.
    ///
    /// # Panics
    /// When `v` is longer than `u32::MAX` bytes.
    pub fn str(&mut self, v: &str) -> &mut Writer {
        self.bytes(v.as_bytes())
    }

    /// A list's count; the caller writes the `n` items after it.
    pub fn list_len(&mut self, n: u32) -> &mut Writer {
        self.u32(n)
    }

    /// An absent option.
    pub fn none(&mut self) -> &mut Writer {
        self.put(&[0])
    }

    /// A present option; the caller writes the value after it.
    pub fn some(&mut self) -> &mut Writer {
        self.put(&[1])
    }

    /// The message, in a plain `Vec` for [`Channel::call`](crate::plugin::Channel::call),
    /// `call_signal`, [`BlockingChannel::call`](crate::plugin::BlockingChannel::call) or
    /// [`HalfCall::reply`](crate::plugin::HalfCall::reply). On a channel made with
    /// [`Channel::secret`](crate::plugin::Channel::secret) the framework wipes it from there on,
    /// sent or refused.
    ///
    /// One that is never handed over is wiped by nobody, even when it came from
    /// [`Writer::sensitive`]: its bytes are freed as they are, and only the app's `ZeroOnFree`
    /// allocator, where it is installed, clears them. So finish a secret message in the call
    /// that sends it, or hold it in a [`Zeroizing`](crate::plugin::Zeroizing) until then. A
    /// sensitive `Writer` dropped without `finish` wipes its buffer.
    pub fn finish(mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }

    fn put(&mut self, data: &[u8]) -> &mut Writer {
        self.reserve(data.len());
        self.buf.extend_from_slice(data);
        self
    }

    /// Room for `more` bytes. A sensitive buffer grows by hand: a `Vec` that reallocates
    /// frees the old copy unwiped.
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

/// The length only: a payload is never printed.
impl fmt::Debug for Writer {
    /// Never the bytes; the length only of a message that is not sensitive.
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

/// Reads one message, field by field. A failed read leaves the reader where it was.
pub struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// A reader at the start of `bytes`.
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, pos: 0 }
    }

    /// One byte.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn u8(&mut self) -> Result<u8, DecodeError> {
        Ok(self.array::<1>()?[0])
    }

    /// A little-endian `u32`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn u32(&mut self) -> Result<u32, DecodeError> {
        self.array().map(u32::from_le_bytes)
    }

    /// A little-endian `u64`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn u64(&mut self) -> Result<u64, DecodeError> {
        self.array().map(u64::from_le_bytes)
    }

    /// A little-endian `i64`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn i64(&mut self) -> Result<i64, DecodeError> {
        self.array().map(i64::from_le_bytes)
    }

    /// A little-endian `f64`.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn f64(&mut self) -> Result<f64, DecodeError> {
        self.array().map(|b| f64::from_bits(u64::from_le_bytes(b)))
    }

    /// One byte, 0 or 1.
    ///
    /// # Errors
    ///
    /// [`DecodeError::BadBool`] for any other byte, and [`DecodeError::Truncated`] when the message ends first.
    pub fn bool(&mut self) -> Result<bool, DecodeError> {
        self.tag(DecodeError::BadBool)
    }

    /// A `u32` length, then that many bytes, borrowed from the message.
    ///
    /// # Errors
    ///
    /// [`DecodeError::Truncated`] when the message ends first.
    pub fn bytes(&mut self) -> Result<&'a [u8], DecodeError> {
        let start = self.pos;
        let len = self.u32()?;
        // A length `usize` cannot hold is longer than any slice: the message ends first.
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

    /// A `u32` length, then that many bytes of UTF-8, borrowed from the message.
    ///
    /// # Errors
    ///
    /// [`DecodeError::BadUtf8`] when the bytes are not UTF-8, and [`DecodeError::Truncated`] when the
    /// message ends first.
    pub fn str(&mut self) -> Result<&'a str, DecodeError> {
        let start = self.pos;
        let data = self.bytes()?;
        std::str::from_utf8(data).map_err(|_| {
            self.pos = start;
            DecodeError::BadUtf8
        })
    }

    /// The count, refused when `count * min_item_bytes` exceeds what is left.
    ///
    /// `min_item_bytes` must be the real smallest encoded size of one item, which is at least
    /// 1 for every kind (a `u8`, `bool` or option tag is 1 byte; a `bytes` or `str` is 4).
    /// It is what keeps a forged count from making the caller allocate: 0 checks nothing.
    ///
    /// # Errors
    ///
    /// [`DecodeError::TooLong`] for a count that cannot fit in what is left, and
    /// [`DecodeError::Truncated`] when the message ends inside the count.
    pub fn list_len(&mut self, min_item_bytes: usize) -> Result<u32, DecodeError> {
        let start = self.pos;
        let count = self.u32()?;
        let left = self.bytes.len() - self.pos;
        // Checked: a count `usize` cannot hold, or an overflowing product, is longer than any
        // message.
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

    /// Whether a value follows.
    ///
    /// # Errors
    ///
    /// [`DecodeError::BadTag`] when the tag is not 0 or 1, and [`DecodeError::Truncated`] when the
    /// message ends first.
    pub fn option(&mut self) -> Result<bool, DecodeError> {
        self.tag(DecodeError::BadTag)
    }

    /// Ends the read: the whole message was read.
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

    /// A 0 / 1 byte; anything else is `bad`.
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

    /// The next `n` bytes, checked against what is left before slicing.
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

/// The position and length only: a payload is never printed.
impl fmt::Debug for Reader<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reader")
            .field("pos", &self.pos)
            .field("len", &self.bytes.len())
            .finish()
    }
}

/// Zeroes a buffer that held a sensitive payload before it is freed or replaced.
fn wipe(buf: &mut Vec<u8>) {
    #[cfg(test)]
    WIPED.with(|w| w.set(w.get() + buf.len()));
    // `Vec::zeroize` zeroes the whole allocation, spare capacity too, and clears it.
    buf.zeroize();
}

#[cfg(test)]
thread_local! {
    /// Bytes [`wipe`] has zeroed on this thread, for tests that each copy is wiped.
    static WIPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The bytes [`wipe`] zeroes on this thread while `f` runs.
#[cfg(test)]
fn wiped_by(f: impl FnOnce()) -> usize {
    WIPED.with(|w| w.set(0));
    f();
    WIPED.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
