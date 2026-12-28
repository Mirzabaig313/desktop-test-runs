//! Reads a SEND request in the layout of `plugins/https/wire-vectors.txt`. `wire::encode` writes
//! it.

use std::fmt;

use framebind_core::plugin::{DecodeError, Reader};
use zeroize::Zeroizing;

use super::WireRequestError;
use crate::Method;
use crate::limits::{MAX_HEADERS, MAX_KEPT_HEADERS};
use crate::wire::{VERSION, method_of_byte};

/// An empty name and an empty value: two lengths.
const MIN_HEADER_BYTES: usize = 8;

/// An empty `str`: one length.
const MIN_KEPT_BYTES: usize = 4;

/// One SEND request as a platform half reads it. The port and the limits stay the `u32`s of the
/// message, so no value is cut before [`WireRequest::check`] reads it.
///
/// The host is a copy in lower case, wiped on drop. The path, the headers, the kept names and the
/// body are borrowed from the payload, which the half has to wipe. `Debug` shows the method,
/// lengths and counts only.
pub struct WireRequest<'a> {
    pub(super) host: Zeroizing<String>,
    pub(super) port: u32,
    pub(super) method: Method,
    pub(super) path: &'a str,
    pub(super) headers: Vec<(&'a str, &'a [u8])>,
    pub(super) kept: Vec<&'a str>,
    pub(super) connect_timeout_ms: u32,
    pub(super) deadline_ms: u32,
    pub(super) max_body_bytes: u32,
    pub(super) body: Option<&'a [u8]>,
}

/// Reads `payload` as a SEND request. Only the layout is read here. [`WireRequest::check`] checks
/// the fields.
///
/// # Errors
///
/// [`WireRequestError::Malformed`] for a message that does not decode, [`WireRequestError::Header`]
/// for more than `MAX_HEADERS` headers, and [`WireRequestError::KeptHeader`] for more than
/// `MAX_KEPT_HEADERS` kept names. Both counts are checked before an item is read.
pub fn decode_request(payload: &[u8]) -> Result<WireRequest<'_>, WireRequestError> {
    let mut reader = Reader::new(payload);
    if reader.u8().map_err(malformed)? != VERSION {
        return Err(WireRequestError::Malformed);
    }
    let host = Zeroizing::new(reader.str().map_err(malformed)?.to_ascii_lowercase());
    let port = reader.u32().map_err(malformed)?;
    let method =
        method_of_byte(reader.u8().map_err(malformed)?).ok_or(WireRequestError::Malformed)?;
    let path = reader.str().map_err(malformed)?;
    let headers = read_headers(&mut reader)?;
    let kept = read_kept(&mut reader)?;
    let connect_timeout_ms = reader.u32().map_err(malformed)?;
    let deadline_ms = reader.u32().map_err(malformed)?;
    let max_body_bytes = reader.u32().map_err(malformed)?;
    let body = if reader.option().map_err(malformed)? {
        Some(reader.bytes().map_err(malformed)?)
    } else {
        None
    };
    reader.finish().map_err(malformed)?;
    Ok(WireRequest {
        host,
        port,
        method,
        path,
        headers,
        kept,
        connect_timeout_ms,
        deadline_ms,
        max_body_bytes,
        body,
    })
}

fn malformed(_: DecodeError) -> WireRequestError {
    WireRequestError::Malformed
}

fn read_headers<'a>(reader: &mut Reader<'a>) -> Result<Vec<(&'a str, &'a [u8])>, WireRequestError> {
    let count = reader.list_len(MIN_HEADER_BYTES).map_err(malformed)?;
    let count = usize::try_from(count)
        .ok()
        .filter(|&count| count <= MAX_HEADERS)
        .ok_or(WireRequestError::Header)?;
    let mut headers = Vec::with_capacity(count);
    for _ in 0..count {
        let name = reader.str().map_err(malformed)?;
        headers.push((name, reader.bytes().map_err(malformed)?));
    }
    Ok(headers)
}

fn read_kept<'a>(reader: &mut Reader<'a>) -> Result<Vec<&'a str>, WireRequestError> {
    let count = reader.list_len(MIN_KEPT_BYTES).map_err(malformed)?;
    let count = usize::try_from(count)
        .ok()
        .filter(|&count| count <= MAX_KEPT_HEADERS)
        .ok_or(WireRequestError::KeptHeader)?;
    let mut kept = Vec::with_capacity(count);
    for _ in 0..count {
        kept.push(reader.str().map_err(malformed)?);
    }
    Ok(kept)
}

impl<'a> WireRequest<'a> {
    /// The host, in lower case.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port, 1 to 65535 once the check passed.
    pub fn port(&self) -> u32 {
        self.port
    }

    /// The method.
    pub fn method(&self) -> Method {
        self.method
    }

    /// The path and query.
    pub fn path(&self) -> &'a str {
        self.path
    }

    /// Each header's name and its value's bytes, in the request's order.
    pub fn headers(&self) -> &[(&'a str, &'a [u8])] {
        &self.headers
    }

    /// The response headers to keep. The reply carries one entry for each, in this order.
    pub fn kept(&self) -> &[&'a str] {
        &self.kept
    }

    /// The bound of the connect step, in ms.
    pub fn connect_timeout_ms(&self) -> u32 {
        self.connect_timeout_ms
    }

    /// The deadline of the whole request, in ms.
    pub fn deadline_ms(&self) -> u32 {
        self.deadline_ms
    }

    /// The largest response body, in bytes, which is also the request body's cap.
    pub fn max_body_bytes(&self) -> u32 {
        self.max_body_bytes
    }

    /// The body. An empty body differs from none.
    pub fn body(&self) -> Option<&'a [u8]> {
        self.body
    }
}

/// Never shows the host, the path, a header or the body.
impl fmt::Debug for WireRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WireRequest")
            .field("method", &self.method)
            .field("host_len", &self.host.len())
            .field("path_len", &self.path.len())
            .field("headers", &self.headers.len())
            .field("kept", &self.kept.len())
            .field("body_len", &self.body.map(<[u8]>::len))
            .finish()
    }
}
