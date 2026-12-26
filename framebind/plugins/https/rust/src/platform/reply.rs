//! The reply writer: a reply to a SEND built in one buffer in the layout of
//! `plugins/https/wire-vectors.txt`, the twin of the reply decoder in `wire/decode.rs`.

use std::fmt;

use zeroize::Zeroize;

use super::ReplyFault;
use crate::limits::{MAX_BODY_BYTES, MAX_KEPT_HEADERS, MAX_KEPT_VALUE_BYTES};
use crate::request::is_header_value;
use crate::wire::{MAX_STATUS, MIN_STATUS, VERSION};

/// The bytes of a `u32` on the wire.
const U32_BYTES: usize = 4;

/// The panic of a writer made with a cap or a kept list no checked request has: a caller's
/// programming error.
const BAD_BOUNDS: &str =
    "ReplyWriter::new with a cap over MAX_BODY_BYTES or more than MAX_KEPT_HEADERS kept values";

/// One reply to a SEND, built in one buffer: the version, the status and the kept values are
/// written by [`new`](Self::new), the body is appended chunk by chunk with
/// [`push_body`](Self::push_body), and [`finish`](Self::finish) writes the body's length in
/// place and hands the buffer on. Kotlin twin `ReplyBuffer`, which builds its array with
/// `:host`'s `dev.framebind.host.plugin.ReplyArray` (the array, its growth, the cap and the
/// wipes).
///
/// The buffer starts with room for the prefix and the size hint, held to the cap, so a
/// `Content-Length` that lies reserves no more than the cap. A body longer than the room grows
/// the buffer by copy into a new one, and the old one is wiped before it is freed. The cap is
/// counted on the bytes pushed, never on a length the response names. The writer holds no other
/// copy, and wipes its buffer when it drops unfinished. `Debug` shows lengths only.
pub struct ReplyWriter {
    buf: Vec<u8>,
    /// Where the body starts; the four bytes before it hold the body's length once finished.
    body_start: usize,
    /// The largest body, in bytes.
    cap: usize,
}

impl ReplyWriter {
    /// A reply with `status` and one entry for each kept name of the request, in its order:
    /// `None` when the response has no such header, else its value. `size_hint` is the body
    /// length the response names, if any (0 when it names none), and `cap` the request's body
    /// cap as the wire carries it,
    /// [`WireRequest::max_body_bytes`](super::WireRequest::max_body_bytes).
    ///
    /// `status` is taken as the platform gives it and compared before any narrowing, so a
    /// status of 65,736 is refused rather than read as 200.
    ///
    /// # Errors
    ///
    /// [`ReplyFault::Status`] for a status outside 100 to 599, and [`ReplyFault::KeptValue`]
    /// for a value over `MAX_KEPT_VALUE_BYTES` or with a byte outside printable ASCII and tab.
    ///
    /// # Panics
    ///
    /// When `cap` is over `MAX_BODY_BYTES` or `kept` holds more than `MAX_KEPT_HEADERS`
    /// entries: a request that passed `WireRequest::check` has neither.
    pub fn new(
        status: i64,
        kept: &[Option<&str>],
        size_hint: usize,
        cap: u32,
    ) -> Result<ReplyWriter, ReplyFault> {
        // A cap `usize` cannot hold is over `MAX_BODY_BYTES` too.
        let cap = usize::try_from(cap).unwrap_or(usize::MAX);
        assert!(
            cap <= MAX_BODY_BYTES && kept.len() <= MAX_KEPT_HEADERS,
            "{BAD_BOUNDS}"
        );
        let status = u32::try_from(status)
            .ok()
            .filter(|status| (MIN_STATUS..=MAX_STATUS).contains(status))
            .ok_or(ReplyFault::Status)?;
        let values_pass = kept
            .iter()
            .flatten()
            .all(|value| value.len() <= MAX_KEPT_VALUE_BYTES && is_header_value(value.as_bytes()));
        if !values_pass {
            return Err(ReplyFault::KeptValue);
        }
        let body_start = prefix_bytes(kept);
        let mut buf = Vec::with_capacity(body_start + size_hint.min(cap));
        buf.push(VERSION);
        buf.extend_from_slice(&status.to_le_bytes());
        buf.extend_from_slice(&wire_len(kept.len()).to_le_bytes());
        for value in kept {
            match value {
                None => buf.push(0),
                Some(value) => {
                    buf.push(1);
                    buf.extend_from_slice(&wire_len(value.len()).to_le_bytes());
                    buf.extend_from_slice(value.as_bytes());
                }
            }
        }
        // The body's length, written by `finish`.
        buf.extend_from_slice(&[0; U32_BYTES]);
        Ok(ReplyWriter {
            buf,
            body_start,
            cap,
        })
    }

    /// Appends `chunk` to the body.
    ///
    /// # Errors
    ///
    /// [`ReplyFault::TooLarge`] when the body would pass the cap; nothing of `chunk` is
    /// appended, and the half cancels the call and drops the writer, which wipes it.
    pub fn push_body(&mut self, chunk: &[u8]) -> Result<(), ReplyFault> {
        let body_len = self.buf.len() - self.body_start;
        if chunk.len() > self.cap - body_len {
            return Err(ReplyFault::TooLarge);
        }
        self.reserve(chunk.len());
        self.buf.extend_from_slice(chunk);
        Ok(())
    }

    /// The finished reply: the body's length written in place, and the buffer handed on as it
    /// is, with any spare room, for the half to give to the call's reply on the sensitive
    /// channel, which wipes it once delivered. The reply decoder moves the body to the front of
    /// that same buffer, so no trimmed copy is made.
    pub fn finish(mut self) -> Vec<u8> {
        let body_len = wire_len(self.buf.len() - self.body_start);
        let at = self.body_start - U32_BYTES;
        self.buf[at..self.body_start].copy_from_slice(&body_len.to_le_bytes());
        std::mem::take(&mut self.buf)
    }

    /// Room for `more` bytes. The buffer grows by hand: a `Vec` that reallocates frees the old
    /// copy unwiped. It doubles, held to the prefix plus the cap, which `push_body` checked
    /// `more` against.
    fn reserve(&mut self, more: usize) {
        let need = self.buf.len() + more;
        if need <= self.buf.capacity() {
            return;
        }
        let limit = self.body_start + self.cap;
        let size = need.max(self.buf.capacity().saturating_mul(2)).min(limit);
        let mut grown = Vec::with_capacity(size);
        grown.extend_from_slice(&self.buf);
        self.buf.zeroize();
        self.buf = grown;
    }
}

impl Drop for ReplyWriter {
    fn drop(&mut self) {
        self.buf.zeroize();
    }
}

/// The reply's length so far and its body's length; never a byte of it.
impl fmt::Debug for ReplyWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplyWriter")
            .field("len", &self.buf.len())
            .field("body_len", &(self.buf.len() - self.body_start))
            .finish()
    }
}

/// The bytes before the body: the version, the status, the kept list's count, each entry (its
/// tag, and for a value its length and bytes), and the body's length.
fn prefix_bytes(kept: &[Option<&str>]) -> usize {
    let entries: usize = kept
        .iter()
        .map(|value| value.map_or(1, |value| 1 + U32_BYTES + value.len()))
        .sum();
    1 + U32_BYTES + U32_BYTES + entries + U32_BYTES
}

/// A length on the wire. Every length here is at most `MAX_BODY_BYTES`, which fits a `u32`.
fn wire_len(len: usize) -> u32 {
    u32::try_from(len).expect("at most MAX_BODY_BYTES, checked in `new` and `push_body`")
}
