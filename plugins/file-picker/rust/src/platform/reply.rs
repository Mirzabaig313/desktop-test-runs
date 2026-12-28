//! Writes the reply to a `PICK` in the layout of `plugins/file-picker/wire-vectors.txt`.
//! `wire/decode.rs` reads it.

use std::fmt;

use zeroize::{Zeroize, Zeroizing};

use super::{ErrorCode, READ_CHUNK_BYTES};
use crate::limits::{MAX_FILE_NAME_BYTES, MAX_TYPE_BYTES};
use crate::options::is_file_type;
use crate::wire::{CLOSED, PICKED, VERSION};

const U32_BYTES: usize = 4;

const OCTET_STREAM: &str = "application/octet-stream";

pub(crate) fn closed_reply() -> PickReply {
    PickReply(Zeroizing::new(vec![VERSION, CLOSED]))
}

/// The finished reply of one picked file, which a source gets only from
/// [`ItemReader::read`](super::ItemReader::read). It is wiped when it drops. `Debug` shows its
/// length only.
pub struct PickReply(Zeroizing<Vec<u8>>);

impl PickReply {
    /// The buffer as it is, with any spare room. From here on nothing here wipes it, so call it
    /// only to hand the reply to the call. The sensitive channel wipes it once delivered, or now if
    /// the call was cancelled.
    pub(crate) fn into_vec(mut self) -> Vec<u8> {
        std::mem::take(&mut *self.0)
    }
}

impl fmt::Debug for PickReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PickReply")
            .field("len", &self.0.len())
            .finish()
    }
}

/// Builds one reply in one buffer. The file's bytes are read into [`room`](Self::room) and counted
/// by [`advance`](Self::advance). [`finish`](Self::finish) writes the lengths in place.
///
/// The cap is held against the bytes read, never the size hint, which may lie. The buffer has room
/// for one byte past the expected end, for the read that finds the file's end or the one byte over
/// the cap. An outgrown buffer is wiped before it is freed.
pub(crate) struct ReplyWriter {
    /// `buf[..filled]` is the reply so far. The bytes after it are room given to a read.
    buf: Zeroizing<Vec<u8>>,
    filled: usize,
    /// The eight bytes before it hold the size and the length.
    data_start: usize,
    cap: usize,
}

impl ReplyWriter {
    /// Cuts `name` to `MAX_FILE_NAME_BYTES` at a character boundary. A `mime_type` that is missing
    /// or outside the grammar becomes `application/octet-stream`. `size_hint` sets the first
    /// capacity, held to `cap`, and nothing else.
    pub(crate) fn new(
        name: &str,
        mime_type: Option<&str>,
        size_hint: Option<u64>,
        cap: usize,
    ) -> ReplyWriter {
        let name = &name[..name.floor_char_boundary(MAX_FILE_NAME_BYTES)];
        let lower = mime_type.and_then(file_type);
        let mime_type = lower.as_ref().map_or(OCTET_STREAM, |lower| lower.as_str());
        let data_start = 2 + U32_BYTES + name.len() + U32_BYTES + mime_type.len() + 2 * U32_BYTES;
        let room = match size_hint {
            Some(size) => usize::try_from(size).map_or(cap, |size| size.min(cap)) + 1,
            None => READ_CHUNK_BYTES.min(cap + 1),
        };
        let mut buf = Zeroizing::new(Vec::with_capacity(data_start + room));
        buf.extend_from_slice(&[VERSION, PICKED]);
        for text in [name, mime_type] {
            buf.extend_from_slice(&wire_len(text.len()).to_le_bytes());
            buf.extend_from_slice(text.as_bytes());
        }
        // The size field and the bytes' length, written by `finish`.
        buf.extend_from_slice(&[0; 2 * U32_BYTES]);
        ReplyWriter {
            filled: buf.len(),
            buf,
            data_start,
            cap,
        }
    }

    /// The room for the next read, 1 to `READ_CHUNK_BYTES` bytes, right after the bytes read so
    /// far. It ends one byte past the cap.
    pub(crate) fn room(&mut self) -> &mut [u8] {
        if self.filled == self.buf.capacity() {
            self.grow();
        }
        let end = (self.filled + READ_CHUNK_BYTES)
            .min(self.buf.capacity())
            .min(self.limit());
        if self.buf.len() < end {
            // Within the capacity, so the buffer stays where it is.
            self.buf.resize(end, 0);
        }
        &mut self.buf[self.filled..end]
    }

    /// Counts the first `read` bytes of the room as the file's.
    ///
    /// # Errors
    ///
    /// `ErrorCode::Unreadable` for a count past the room, which no honest reader gives, and
    /// `ErrorCode::TooLarge` once the file is over the cap. The caller then drops the writer.
    pub(crate) fn advance(&mut self, read: usize) -> Result<(), ErrorCode> {
        if read > self.buf.len() - self.filled {
            return Err(ErrorCode::Unreadable);
        }
        self.filled += read;
        if self.filled - self.data_start > self.cap {
            return Err(ErrorCode::TooLarge);
        }
        Ok(())
    }

    pub(crate) fn finish(mut self) -> PickReply {
        // A reader may have written past its count. Those bytes are not the file's.
        self.buf[self.filled..].zeroize();
        self.buf.truncate(self.filled);
        let size = wire_len(self.filled - self.data_start).to_le_bytes();
        let fields = &mut self.buf[self.data_start - 2 * U32_BYTES..self.data_start];
        fields[..U32_BYTES].copy_from_slice(&size);
        fields[U32_BYTES..].copy_from_slice(&size);
        PickReply(self.buf)
    }

    /// The longest the buffer gets: everything before the bytes, the cap, and one byte.
    fn limit(&self) -> usize {
        self.data_start + self.cap + 1
    }

    /// Moves the reply to a buffer of twice the size, at least a chunk more, held to the limit. A
    /// `Vec` that reallocates itself would free the old copy unwiped.
    fn grow(&mut self) {
        let size = (self.buf.capacity() * 2)
            .max(self.filled + READ_CHUNK_BYTES)
            .min(self.limit());
        let mut grown = Zeroizing::new(Vec::with_capacity(size));
        grown.extend_from_slice(&self.buf[..self.filled]);
        // The old buffer is wiped as it drops.
        self.buf = grown;
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.buf.capacity()
    }

    #[cfg(test)]
    pub(crate) fn data_start(&self) -> usize {
        self.data_start
    }
}

/// The type a reply carries for the platform's `raw` type. Parameters are not cut off: a type with
/// `;` is outside the grammar.
fn file_type(raw: &str) -> Option<Zeroizing<String>> {
    if raw.len() > MAX_TYPE_BYTES {
        return None;
    }
    let lower = Zeroizing::new(raw.to_ascii_lowercase());
    is_file_type(&lower).then_some(lower)
}

/// Every length here is under `MAX_MESSAGE_BYTES`, which fits a `u32`.
fn wire_len(len: usize) -> u32 {
    u32::try_from(len).expect("at most MAX_PICKED_FILE_BYTES, checked in `new` and `advance`")
}
