//! Reads a platform half's reply to a SEND. The reply is hostile input: it is read strictly and
//! refused whole when any field is outside the layout.

use framebind_core::plugin::{DecodeError, Payload, Reader};
use zeroize::{Zeroize, Zeroizing};

use super::VERSION;
use crate::error::HttpsError;
use crate::limits::MAX_KEPT_VALUE_BYTES;
use crate::request::is_header_value;
use crate::response::{KeptHeader, Response};

/// HTTP's status codes are 100 to 599 (RFC 9110, section 15).
pub(crate) const MIN_STATUS: u32 = 100;

pub(crate) const MAX_STATUS: u32 = 599;

const MIN_ENTRY_BYTES: usize = 1;

struct Fields {
    status: u16,
    values: Vec<Option<Zeroizing<String>>>,
    body_len: usize,
}

/// Reads `reply` as the answer to a request that kept the names `kept`, with the body cap
/// `max_body_bytes`.
///
/// The reply's buffer is wiped on every path. The body moves to the front of that same buffer, so
/// no second copy of it is made.
///
/// # Errors
///
/// `HttpsError::Malformed` when the version is not 1, the status is outside 100 to 599, the entry
/// count is not `kept.len()`, an option tag is not 0 or 1, a value is not UTF-8, holds a byte other
/// than printable ASCII and tab or is over `MAX_KEPT_VALUE_BYTES`, the body is over
/// `max_body_bytes`, the message ends early or a byte follows the body.
pub(crate) fn decode_reply(
    reply: Payload,
    kept: &[String],
    max_body_bytes: usize,
) -> Result<Response, HttpsError> {
    decode_bytes(reply.into_vec(), kept, max_body_bytes)
}

/// `decode_reply` on the bare bytes. The fuzz entry calls it too, as only `framebind-core` can make
/// a `Payload`.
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

fn malformed(_: DecodeError) -> HttpsError {
    HttpsError::Malformed
}

/// The checked fields of `bytes`, which must end with the body. `kept` is the number of kept names.
fn read_fields(bytes: &[u8], kept: usize, max_body_bytes: usize) -> Result<Fields, HttpsError> {
    let mut reader = Reader::new(bytes);
    if reader.u8().map_err(malformed)? != VERSION {
        return Err(HttpsError::Malformed);
    }
    // Compared as the `u32` it is in the message: a cast first would read 65,736 as 200.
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

/// One kept entry. A control byte other than tab is refused, so no value the app reads can end or
/// split a header line.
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

/// Moves the last `body_len` bytes, the body, to the front of the same buffer. Every byte after
/// them is zeroed: the status, the kept values and the old tail.
fn move_body_to_front(bytes: &mut Vec<u8>, body_len: usize) {
    // The message ends right after the body, so this does not underflow.
    let start = bytes.len() - body_len;
    bytes.copy_within(start.., 0);
    bytes[body_len..].zeroize();
    bytes.truncate(body_len);
}
