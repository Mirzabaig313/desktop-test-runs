//! The reply decoder: a platform half's reply to a SEND, read strictly and refused whole when any
//! field is outside the layout, with the body moved to the front of the reply's own buffer.

use framebind_core::plugin::{DecodeError, Payload, Reader};
use zeroize::{Zeroize, Zeroizing};

use super::VERSION;
use crate::error::HttpsError;
use crate::limits::MAX_KEPT_VALUE_BYTES;
use crate::request::is_header_value;
use crate::response::{KeptHeader, Response};

/// The lowest status a reply may carry: HTTP's status codes are 100 to 599 (RFC 9110, section
/// 15).
pub(crate) const MIN_STATUS: u32 = 100;

/// The highest status a reply may carry.
pub(crate) const MAX_STATUS: u32 = 599;

/// The smallest kept entry on the wire: its option tag alone.
const MIN_ENTRY_BYTES: usize = 1;

/// What a reply holds before its body: the status, one value for each kept name, and the body's
/// length.
struct Fields {
    status: u16,
    values: Vec<Option<Zeroizing<String>>>,
    body_len: usize,
}

/// Reads `reply` as the answer to a request that kept the names `kept`, in that order, with the
/// body cap `max_body_bytes`.
///
/// The reply's buffer leaves the `Payload` wrapped in `Zeroizing`, so it is wiped on every path:
/// a refused reply before its block is freed, a decoded one when its `Response` drops. The body
/// moves to the front of that same buffer and the bytes after it are zeroed, so no second copy
/// of a body of up to `MAX_BODY_BYTES` is made.
///
/// # Errors
///
/// `HttpsError::Malformed` when the version is not 1, the status is outside 100 to 599, the
/// entry count is not `kept.len()`, an option tag is not 0 or 1, a value is not UTF-8, holds a
/// byte other than printable ASCII and tab or is over `MAX_KEPT_VALUE_BYTES`, the body is over
/// `max_body_bytes`, the message ends early or a byte follows the body.
pub(crate) fn decode_reply(
    reply: Payload,
    kept: &[String],
    max_body_bytes: usize,
) -> Result<Response, HttpsError> {
    decode_bytes(Zeroizing::new(reply.into_vec()), kept, max_body_bytes)
}

/// `decode_reply` on the reply's bytes, already out of the `Payload` and wrapped to be wiped.
/// The fuzz entry calls it too, because a `Payload` is made only inside `framebind-core`.
pub(crate) fn decode_bytes(
    mut bytes: Zeroizing<Vec<u8>>,
    kept: &[String],
    max_body_bytes: usize,
) -> Result<Response, HttpsError> {
    let fields = read_fields(&bytes, kept.len(), max_body_bytes)?;
    move_body_to_front(&mut bytes, fields.body_len);
    let kept: Vec<KeptHeader> = kept.iter().cloned().zip(fields.values).collect();
    Ok(Response::new(fields.status, kept, bytes))
}

/// Any failure of the codec refuses the whole reply.
fn malformed(_: DecodeError) -> HttpsError {
    HttpsError::Malformed
}

/// The fields of `bytes` up to the body, checked against `kept`, the number of kept names, and
/// `max_body_bytes`; the reader must then be at the end of the message.
fn read_fields(bytes: &[u8], kept: usize, max_body_bytes: usize) -> Result<Fields, HttpsError> {
    let mut reader = Reader::new(bytes);
    if reader.u8().map_err(malformed)? != VERSION {
        return Err(HttpsError::Malformed);
    }
    // Compared as the u32 it is on the wire: a cast first would read 65,736 as 200.
    let status = reader.u32().map_err(malformed)?;
    if !(MIN_STATUS..=MAX_STATUS).contains(&status) {
        return Err(HttpsError::Malformed);
    }
    let status = u16::try_from(status).map_err(|_| HttpsError::Malformed)?;
    let count = reader.list_len(MIN_ENTRY_BYTES).map_err(malformed)?;
    if usize::try_from(count) != Ok(kept) {
        return Err(HttpsError::Malformed);
    }
    // `kept` is the request's own count, at most `MAX_KEPT_HEADERS`, never the reply's.
    let mut values = Vec::with_capacity(kept);
    for _ in 0..kept {
        values.push(read_value(&mut reader)?);
    }
    let body_len = reader.bytes().map_err(malformed)?.len();
    if body_len > max_body_bytes {
        return Err(HttpsError::Malformed);
    }
    reader.finish().map_err(malformed)?;
    Ok(Fields {
        status,
        values,
        body_len,
    })
}

/// One kept entry: none, or a value of printable ASCII and tab of at most
/// `MAX_KEPT_VALUE_BYTES`, copied into a buffer that is wiped on drop. A CR, LF, NUL or other
/// control byte is refused, so no value the app reads can end or split a header line.
fn read_value(reader: &mut Reader<'_>) -> Result<Option<Zeroizing<String>>, HttpsError> {
    if !reader.option().map_err(malformed)? {
        return Ok(None);
    }
    let value = reader.str().map_err(malformed)?;
    if value.len() > MAX_KEPT_VALUE_BYTES || !is_header_value(value.as_bytes()) {
        return Err(HttpsError::Malformed);
    }
    Ok(Some(Zeroizing::new(value.to_owned())))
}

/// Moves the body, the last `body_len` bytes of `bytes`, to the front of the same buffer, zeroes
/// every byte after it (the status, the kept values and the old body's tail) and cuts them off.
/// The buffer keeps its address and capacity: it is the reply's own.
fn move_body_to_front(bytes: &mut Vec<u8>, body_len: usize) {
    // The reader ended at the end of the message right after the body, so the body is the
    // message's last `body_len` bytes and this does not underflow.
    let start = bytes.len() - body_len;
    bytes.copy_within(start.., 0);
    bytes[body_len..].zeroize();
    bytes.truncate(body_len);
}
