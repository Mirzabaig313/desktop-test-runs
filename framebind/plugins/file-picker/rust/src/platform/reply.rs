//! The reply writer: a reply to a `PICK` built in one buffer in the layout of
//! `plugins/file-picker/wire-vectors.txt`, the twin of the reply decoder in `wire/decode.rs`.

use std::fmt;

use zeroize::{Zeroize, Zeroizing};

use super::{ErrorCode, READ_CHUNK_BYTES};
use crate::limits::{MAX_FILE_NAME_BYTES, MAX_TYPE_BYTES};
use crate::options::is_file_type;
use crate::wire::{CLOSED, PICKED, VERSION};

/// The bytes of a `u32` on the wire.
const U32_BYTES: usize = 4;

/// The type sent for a file whose type the platform does not give, or gives outside the grammar.
/// Kotlin twin `FileTypes.OCTET_STREAM`.
const OCTET_STREAM: &str = "application/octet-stream";

/// The reply of a picker the user closed. Kotlin twin `PickReply.closed`.
pub(crate) fn closed_reply() -> PickReply {
    PickReply(Zeroizing::new(vec![VERSION, CLOSED]))
}

/// The finished reply of one picked file, which a source gets only from
/// [`ItemReader::read`](super::ItemReader::read): the version, the name, the type, the size and
/// the bytes in one buffer.
///
/// It is wiped when it drops, so a pick that ends another way leaves nothing. `Debug` shows its
/// length only.
pub struct PickReply(Zeroizing<Vec<u8>>);

impl PickReply {
    /// The buffer as it is, with any spare room, for the call's reply on the sensitive channel,
    /// which wipes it once delivered, or now if the call was cancelled. From here on nothing else
    /// does, so it is called in the hand-over itself. The reply decoder moves the file's bytes to the front of
    /// that same buffer, so no trimmed copy is made.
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

/// One reply with a file, built in one buffer: [`new`](Self::new) writes the version, the result,
/// the name and the type and leaves room for the two length fields; the file's bytes are read
/// into [`room`](Self::room) and counted by [`advance`](Self::advance); [`finish`](Self::finish)
/// writes the lengths in place. Kotlin twin `PickReply` over `:host`'s `ReplyArray`.
///
/// The cap is counted on the bytes read, never on the size hint, which may lie. The buffer has
/// room for one byte past the bytes it expects: the read that finds the file's end, or the one
/// byte over the cap, needs it. A buffer that is outgrown is wiped before it is freed, and so is
/// the last one when the writer drops unfinished.
pub(crate) struct ReplyWriter {
    /// `buf[..filled]` is the reply so far; the bytes after it are room given to a read.
    buf: Zeroizing<Vec<u8>>,
    filled: usize,
    /// Where the file's bytes start; the eight bytes before it hold their size and length.
    data_start: usize,
    /// The largest file, in bytes.
    cap: usize,
}

impl ReplyWriter {
    /// A reply for a file named `name`, cut to `MAX_FILE_NAME_BYTES` at a character boundary, of
    /// `mime_type`, lower-cased in ASCII, or `application/octet-stream` for none or for one
    /// outside the grammar of a file's type.
    ///
    /// `size_hint` is the file's size as the platform reports it, which `ItemReader::read`
    /// compared with the cap. Here it sets the first capacity, held to `cap`, and nothing else.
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
    /// far: every read lands where the reply carries it. It ends one byte past the cap.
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
    /// `ErrorCode::TooLarge` once the file is over the cap; the caller drops the writer.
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

    /// The finished reply, with the size and the bytes' length written in place.
    pub(crate) fn finish(mut self) -> PickReply {
        // What a reader wrote past its count is not the file's.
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

    /// Moves the reply to a buffer of twice the room, at least a chunk more, held to the limit.
    /// It grows by hand: a `Vec` that reallocates frees the old copy unwiped.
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

/// The type a reply carries for the platform's `raw` type: lower-cased in ASCII, then kept when
/// it is a file's type. Parameters are not cut off: a type with `;` is outside the grammar.
/// Kotlin twin `FileTypes.fileType`.
fn file_type(raw: &str) -> Option<Zeroizing<String>> {
    if raw.len() > MAX_TYPE_BYTES {
        return None;
    }
    let lower = Zeroizing::new(raw.to_ascii_lowercase());
    is_file_type(&lower).then_some(lower)
}

/// A length on the wire: a name's, a type's or a file's within the cap, each under
/// `MAX_MESSAGE_BYTES`, which fits a `u32`.
fn wire_len(len: usize) -> u32 {
    u32::try_from(len).expect("at most MAX_PICKED_FILE_BYTES, checked in `new` and `advance`")
}
