//! Writes the reply to a SEND in the layout of `plugins/https/wire-vectors.txt`. `wire/decode.rs`
//! reads it.

use std::fmt;

use zeroize::{Zeroize, Zeroizing};

use super::ReplyError;
use super::pieces::Pieces;
use crate::limits::{MAX_BODY_BYTES, MAX_KEPT_HEADERS, MAX_KEPT_VALUE_BYTES};
use crate::request::is_header_value;
use crate::wire::{MAX_STATUS, MIN_STATUS, VERSION};

const U32_BYTES: usize = 4;

const BAD_BOUNDS: &str =
    "ReplyWriter::new with a cap over MAX_BODY_BYTES or more than MAX_KEPT_HEADERS kept values";

/// Builds one reply to a SEND. [`new`](Self::new) takes the status and the kept values,
/// [`push_body`](Self::push_body) appends the body chunk by chunk, and [`finish`](Self::finish)
/// gives the reply in one buffer.
///
/// The cap is held against the bytes pushed, never against a length the response names. The first
/// buffer has room for the size hint, held to the cap, so a `Content-Length` that lies reserves no
/// more than the cap. What goes past the hint is kept in pieces of 64 KiB until `finish` moves them
/// into one buffer.
///
/// Every buffer that holds a byte of the reply is wiped before it is freed, also when the writer
/// drops unfinished. `Debug` shows lengths only.
pub struct ReplyWriter {
    /// The prefix, then the body up to `named` bytes. It never grows, as a `Vec` that reallocates
    /// frees the old copy unwiped.
    buf: Vec<u8>,
    /// The four bytes before it hold the body's length once finished.
    body_start: usize,
    /// The room for the body in `buf`: the size hint, held to the cap.
    named: usize,
    /// The body past `named`.
    pieces: Pieces,
    cap: usize,
}

impl ReplyWriter {
    /// Starts a reply with `status` and one entry for each kept name of the request, in its order:
    /// `None` when the response has no such header. `size_hint` is the body length the response
    /// names, 0 for none. `cap` is the request's body cap,
    /// [`WireRequest::max_body_bytes`](super::WireRequest::max_body_bytes).
    ///
    /// Pass `status` as the platform gives it. It is compared before any narrowing, so 65,736 is
    /// refused rather than read as 200.
    ///
    /// # Errors
    ///
    /// [`ReplyError::Status`] for a status outside 100 to 599, and [`ReplyError::KeptValue`] for a
    /// value over `MAX_KEPT_VALUE_BYTES` or with a byte outside printable ASCII and tab.
    ///
    /// # Panics
    ///
    /// When `cap` is over `MAX_BODY_BYTES` or `kept` holds more than `MAX_KEPT_HEADERS` entries. A
    /// request that passed `WireRequest::check` has neither.
    pub fn new(
        status: i64,
        kept: &[Option<&str>],
        size_hint: usize,
        cap: u32,
    ) -> Result<ReplyWriter, ReplyError> {
        // A cap that `usize` cannot hold is over `MAX_BODY_BYTES` too.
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
    /// [`ReplyError::TooLarge`] when the body would pass the cap. Nothing of `chunk` is appended.
    /// The half then cancels the call and drops the writer, which wipes it.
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

    /// Returns the finished reply, for the half to give to the call. The sensitive channel wipes it
    /// once delivered. From here on nothing here does.
    pub fn finish(mut self) -> Vec<u8> {
        let body_len = wire_len(self.body_len());
        let at = self.body_start - U32_BYTES;
        self.buf[at..self.body_start].copy_from_slice(&body_len.to_le_bytes());
        if self.pieces.len() == 0 {
            return std::mem::take(&mut self.buf);
        }
        let pieces = std::mem::replace(&mut self.pieces, Pieces::new(0));
        // The allocator's zeros: for a large block the system fills in those pages when they are
        // first written, so the reply takes memory as the pieces give theirs back.
        let mut reply = Zeroizing::new(vec![0; self.buf.len() + pieces.len()]);
        let (first, rest) = reply.split_at_mut(self.buf.len());
        pieces.move_into(rest);
        first.copy_from_slice(&self.buf);
        std::mem::take(&mut *reply)
    }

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

/// Never shows a byte of the reply.
impl fmt::Debug for ReplyWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplyWriter")
            .field("len", &(self.body_start + self.body_len()))
            .field("body_len", &self.body_len())
            .finish()
    }
}

/// The version, the status, the kept list's count, each entry (its tag, and for a value its length
/// and bytes), and the body's length.
fn prefix_bytes(kept: &[Option<&str>]) -> usize {
    let entries: usize = kept
        .iter()
        .map(|value| value.map_or(1, |value| 1 + U32_BYTES + value.len()))
        .sum();
    1 + U32_BYTES + U32_BYTES + entries + U32_BYTES
}

fn wire_len(len: usize) -> u32 {
    u32::try_from(len).expect("at most MAX_BODY_BYTES, checked in `new` and `push_body`")
}
