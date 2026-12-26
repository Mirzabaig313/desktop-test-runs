//! The reply writer: a reply to a SEND, handed on in one buffer in the layout of
//! `plugins/https/wire-vectors.txt`, the twin of the reply decoder in `wire/decode.rs`.

use std::fmt;

use zeroize::{Zeroize, Zeroizing};

use super::ReplyError;
use super::pieces::Pieces;
use crate::limits::{MAX_BODY_BYTES, MAX_KEPT_HEADERS, MAX_KEPT_VALUE_BYTES};
use crate::request::is_header_value;
use crate::wire::{MAX_STATUS, MIN_STATUS, VERSION};

/// The bytes of a `u32` on the wire.
const U32_BYTES: usize = 4;

/// The panic of a writer made with a cap or a kept list no checked request has: a caller's
/// programming error.
const BAD_BOUNDS: &str =
    "ReplyWriter::new with a cap over MAX_BODY_BYTES or more than MAX_KEPT_HEADERS kept values";

/// One reply to a SEND: the version, the status and the kept values are written by
/// [`new`](Self::new), the body is appended chunk by chunk with [`push_body`](Self::push_body),
/// and [`finish`](Self::finish) writes the body's length and hands the reply on in one buffer.
/// Kotlin twin `ReplyBuffer`, which builds its array with `:host`'s
/// `dev.framebind.host.plugin.ReplyArray` (the array, its growth, the cap and the wipes).
///
/// The first buffer has room for the prefix and the size hint, held to the cap, so a
/// `Content-Length` that lies reserves no more than the cap. A body no longer than its hint is
/// built there and never copied. What goes past the hint, or the whole body with none, is kept in
/// pieces of 64 KiB, which `finish` moves into one buffer of the reply's length: each piece is
/// wiped and freed once it is copied, so a body with no named length is in memory once, and one
/// piece of it twice. The part a hint that is too short made room for is in memory twice at that
/// moment.
///
/// The cap is counted on the bytes pushed, never on a length the response names. No buffer that
/// holds a byte of the reply grows: a `Vec` that reallocates frees the old copy unwiped. Every
/// buffer is wiped before it is freed, also when the writer drops unfinished. `Debug` shows
/// lengths only.
pub struct ReplyWriter {
    /// The prefix, then the body up to `named` bytes.
    buf: Vec<u8>,
    /// Where the body starts; the four bytes before it hold the body's length once finished.
    body_start: usize,
    /// The room for the body in `buf`: the size hint, held to the cap.
    named: usize,
    /// The body past `named`.
    pieces: Pieces,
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
    /// [`ReplyError::Status`] for a status outside 100 to 599, and [`ReplyError::KeptValue`]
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
    ) -> Result<ReplyWriter, ReplyError> {
        // A cap `usize` cannot hold is over `MAX_BODY_BYTES` too.
        let cap = usize::try_from(cap).unwrap_or(usize::MAX);
        assert!(
            cap <= MAX_BODY_BYTES && kept.len() <= MAX_KEPT_HEADERS,
            "{BAD_BOUNDS}"
        );
        let status = u32::try_from(status)
            .ok()
            .filter(|status| (MIN_STATUS..=MAX_STATUS).contains(status))
            .ok_or(ReplyError::Status)?;
        let values_pass = kept
            .iter()
            .flatten()
            .all(|value| value.len() <= MAX_KEPT_VALUE_BYTES && is_header_value(value.as_bytes()));
        if !values_pass {
            return Err(ReplyError::KeptValue);
        }
        let body_start = prefix_bytes(kept);
        let named = size_hint.min(cap);
        let mut buf = Vec::with_capacity(body_start + named);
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
            named,
            pieces: Pieces::new(cap - named),
            cap,
        })
    }

    /// Appends `chunk` to the body.
    ///
    /// # Errors
    ///
    /// [`ReplyError::TooLarge`] when the body would pass the cap; nothing of `chunk` is
    /// appended, and the half cancels the call and drops the writer, which wipes it.
    pub fn push_body(&mut self, chunk: &[u8]) -> Result<(), ReplyError> {
        if chunk.len() > self.cap - self.body_len() {
            return Err(ReplyError::TooLarge);
        }
        let room = self.body_start + self.named - self.buf.len();
        let (named, past) = chunk.split_at(chunk.len().min(room));
        // Within the capacity `new` gave it, so the buffer stays where it is.
        self.buf.extend_from_slice(named);
        self.pieces.push(past);
        Ok(())
    }

    /// The finished reply, for the half to give to the call's reply on the sensitive channel,
    /// which wipes it once delivered. The reply decoder moves the body to the front of that same
    /// buffer.
    ///
    /// A body within its size hint is in the first buffer, which is handed on as it is, with any
    /// spare room. Any other is moved into a buffer of the reply's length.
    pub fn finish(mut self) -> Vec<u8> {
        let body_len = wire_len(self.body_len());
        let at = self.body_start - U32_BYTES;
        self.buf[at..self.body_start].copy_from_slice(&body_len.to_le_bytes());
        if self.pieces.len() == 0 {
            return std::mem::take(&mut self.buf);
        }
        let pieces = std::mem::replace(&mut self.pieces, Pieces::new(0));
        // Zeros from the allocator: for a large block they are pages the system fills in when they
        // are first written, so the reply takes memory as the pieces give theirs back.
        let mut reply = Zeroizing::new(vec![0; self.buf.len() + pieces.len()]);
        let (first, rest) = reply.split_at_mut(self.buf.len());
        pieces.move_into(rest);
        first.copy_from_slice(&self.buf);
        std::mem::take(&mut *reply)
    }

    /// The bytes of the body so far.
    fn body_len(&self) -> usize {
        self.buf.len() - self.body_start + self.pieces.len()
    }
}

/// The pieces wipe themselves.
impl Drop for ReplyWriter {
    fn drop(&mut self) {
        self.buf.zeroize();
    }
}

/// The reply's length so far and its body's length; never a byte of it.
impl fmt::Debug for ReplyWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplyWriter")
            .field("len", &(self.body_start + self.body_len()))
            .field("body_len", &self.body_len())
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
