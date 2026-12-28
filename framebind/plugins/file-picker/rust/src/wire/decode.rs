//! Reads a platform half's reply to a `PICK`. The reply is hostile input: it is read strictly and
//! refused whole when any field is outside the layout.

use framebind_core::plugin::{DecodeError, Payload, Reader};
use zeroize::{Zeroize, Zeroizing};

use super::{CLOSED, PICKED, VERSION};
use crate::error::PickError;
use crate::limits::MAX_FILE_NAME_BYTES;
use crate::options::is_file_type;
use crate::picked::PickedFile;

struct Fields {
    name: Zeroizing<String>,
    mime_type: Zeroizing<String>,
    len: usize,
}

/// Reads `reply` with the file cap `max_file_bytes`. `None` for a closed picker.
///
/// The reply's buffer is wiped on every path. The file's bytes move to the front of that same
/// buffer, so no second copy of them is made.
///
/// # Errors
///
/// `PickError::TooLarge` when the size field is over `max_file_bytes`. `PickError::Unreadable` when
/// the version is not 1, the result byte is not 0 or 1, the name is not UTF-8 or is over
/// `MAX_FILE_NAME_BYTES`, the type is not a file type of at most `MAX_TYPE_BYTES`, the size field
/// differs from the bytes' length, the message ends early or a byte follows its last field.
pub(crate) fn decode_reply(
    reply: Payload,
    max_file_bytes: usize,
) -> Result<Option<PickedFile>, PickError> {
    decode_bytes(reply.into_vec(), max_file_bytes)
}

/// `decode_reply` on the bare bytes. The fuzz entry calls it too, as only `framebind-core` can make
/// a `Payload`.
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

fn unreadable(_: DecodeError) -> PickError {
    PickError::Unreadable
}

/// The checked fields of `bytes`, or `None` for a closed picker. `bytes` must end with the last
/// field.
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
    // Compared as the `u32` it is in the message, so no cast can make two sizes equal.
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

/// Moves the last `len` bytes, the file's, to the front of the same buffer. Every byte after them
/// is zeroed: the header, the name, the type and the old tail.
fn move_bytes_to_front(bytes: &mut Vec<u8>, len: usize) {
    // The message ends right after the file's bytes, so this does not underflow.
    let start = bytes.len() - len;
    bytes.copy_within(start.., 0);
    bytes[len..].zeroize();
    bytes.truncate(len);
}
