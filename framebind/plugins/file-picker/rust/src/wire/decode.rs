//! The reply decoder: a platform half's reply to a `PICK`, read strictly and refused whole when
//! any field is outside the layout, with the file's bytes moved to the front of the reply's own
//! buffer.

use framebind_core::plugin::{DecodeError, Payload, Reader};
use zeroize::{Zeroize, Zeroizing};

use super::VERSION;
use crate::error::PickError;
use crate::limits::MAX_FILE_NAME_BYTES;
use crate::options::is_file_type;
use crate::picked::PickedFile;

/// The result byte of a closed picker: nothing follows it.
const CLOSED: u8 = 0;

/// The result byte of a picked file: the name, the type, the size field and the bytes follow.
const PICKED: u8 = 1;

/// What a picked reply holds before its bytes, copied into buffers that are wiped on drop, and
/// the bytes' length.
struct Fields {
    name: Zeroizing<String>,
    mime_type: Zeroizing<String>,
    len: usize,
}

/// Reads `reply` as the answer to a `PICK`, with the file cap `max_file_bytes`: `None` for a
/// closed picker, else the picked file.
///
/// The reply's buffer leaves the `Payload` wrapped in `Zeroizing`, so it is wiped on every path:
/// a refused reply before its block is freed, a decoded one when its `PickedFile` drops. The
/// file's bytes move to the front of that same buffer and the bytes after them are zeroed, so no
/// second copy of a file of up to `MAX_PICKED_FILE_BYTES` is made.
///
/// # Errors
///
/// `PickError::TooLarge` when the size field is over `max_file_bytes`. `PickError::Unreadable`
/// when the version is not 1, the result byte is not 0 or 1, the name is not UTF-8 or is over
/// `MAX_FILE_NAME_BYTES`, the type is not a file type of at most `MAX_TYPE_BYTES`, the size field
/// differs from the bytes' length, the message ends early or a byte follows its last field.
pub(crate) fn decode_reply(
    reply: Payload,
    max_file_bytes: usize,
) -> Result<Option<PickedFile>, PickError> {
    decode_bytes(Zeroizing::new(reply.into_vec()), max_file_bytes)
}

/// `decode_reply` on the reply's bytes, already out of the `Payload` and wrapped to be wiped.
/// The fuzz entry calls it too, because a `Payload` is made only inside `framebind-core`.
pub(crate) fn decode_bytes(
    mut bytes: Zeroizing<Vec<u8>>,
    max_file_bytes: usize,
) -> Result<Option<PickedFile>, PickError> {
    let Some(fields) = read_fields(&bytes, max_file_bytes)? else {
        return Ok(None);
    };
    move_bytes_to_front(&mut bytes, fields.len);
    Ok(Some(PickedFile::new(fields.name, fields.mime_type, bytes)))
}

/// Any failure of the codec refuses the whole reply.
fn unreadable(_: DecodeError) -> PickError {
    PickError::Unreadable
}

/// The fields of `bytes` up to the file's bytes, checked against the limits and `max_file_bytes`;
/// `None` for a closed picker. The reader must then be at the end of the message.
fn read_fields(bytes: &[u8], max_file_bytes: usize) -> Result<Option<Fields>, PickError> {
    let mut reader = Reader::new(bytes);
    if reader.u8().map_err(unreadable)? != VERSION {
        return Err(PickError::Unreadable);
    }
    match reader.u8().map_err(unreadable)? {
        CLOSED => {
            reader.finish().map_err(unreadable)?;
            return Ok(None);
        }
        PICKED => {}
        _ => return Err(PickError::Unreadable),
    }
    let name = reader.str().map_err(unreadable)?;
    if name.len() > MAX_FILE_NAME_BYTES {
        return Err(PickError::Unreadable);
    }
    let name = Zeroizing::new(name.to_owned());
    let mime_type = reader.str().map_err(unreadable)?;
    if !is_file_type(mime_type) {
        return Err(PickError::Unreadable);
    }
    let mime_type = Zeroizing::new(mime_type.to_owned());
    let len = read_file_len(&mut reader, max_file_bytes)?;
    reader.finish().map_err(unreadable)?;
    Ok(Some(Fields {
        name,
        mime_type,
        len,
    }))
}

/// The size field, held to `max_file_bytes`, then the bytes, whose length must equal it.
fn read_file_len(reader: &mut Reader<'_>, max_file_bytes: usize) -> Result<usize, PickError> {
    // Compared as the u32 it is on the wire, so no cast can make two sizes equal.
    let size = reader.u32().map_err(unreadable)?;
    if usize::try_from(size).map_or(true, |size| size > max_file_bytes) {
        return Err(PickError::TooLarge);
    }
    let len = reader.bytes().map_err(unreadable)?.len();
    if u32::try_from(len) != Ok(size) {
        return Err(PickError::Unreadable);
    }
    Ok(len)
}

/// Moves the file's bytes, the last `len` bytes of `bytes`, to the front of the same buffer,
/// zeroes every byte after them (the header, the name, the type and the old bytes' tail) and cuts
/// them off. The buffer keeps its address and capacity: it is the reply's own.
fn move_bytes_to_front(bytes: &mut Vec<u8>, len: usize) {
    // The reader ended at the end of the message right after the file's bytes, so they are the
    // message's last `len` bytes and this does not underflow.
    let start = bytes.len() - len;
    bytes.copy_within(start.., 0);
    bytes[len..].zeroize();
    bytes.truncate(len);
}
