//! The request reader: a SEND request in the layout of `plugins/https/wire-vectors.txt`, read
//! strictly, the twin of the encoder in `wire/mod.rs`.

use std::fmt;

use framebind_core::plugin::{DecodeError, Reader};
use zeroize::Zeroizing;

use super::WireRequestError;
use crate::Method;
use crate::limits::{MAX_HEADERS, MAX_KEPT_HEADERS};
use crate::wire::{VERSION, method_of_byte};

/// The smallest encoded header: an empty name and an empty value, two lengths.
const MIN_HEADER_BYTES: usize = 8;

/// The smallest encoded kept name: an empty `str`, one length.
const MIN_KEPT_BYTES: usize = 4;

/// One SEND request as a platform half reads it, borrowed from the payload: the fields of the
/// request layout of `plugins/https/wire-vectors.txt`, with the port and the three limits kept
/// as the `u32`s they are on the wire, so no value is cut before [`WireRequest::check`] reads
/// it. Kotlin twin `HttpsRequest`.
///
/// The host is a copy, lower-cased in ASCII as it is read (a non-ASCII letter stays as it is
/// and fails the check), wiped on drop. The path, the headers, the kept names and the body are
/// borrowed: the payload is the half's to wipe once the request is dropped. `Debug` shows the
/// method, lengths and counts only.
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

/// Reads `payload` as a SEND request. Kotlin twin `RequestReader.read`.
///
/// Only the layout is read here: every check of the fields against the half's allowed hosts
/// and the framework's caps is [`WireRequest::check`]'s, which the half runs before any
/// connection. A refused request leaves no copy: the lower-case host is wiped as it drops.
///
/// # Errors
///
/// [`WireRequestError::Malformed`] for a version other than 1, a method byte above 4, a message that
/// ends early, holds text that is not UTF-8 or a count longer than the bytes left, an option
/// tag other than 0 or 1, or a byte after the body; [`WireRequestError::Header`] for more than
/// `MAX_HEADERS` headers and [`WireRequestError::KeptHeader`] for more than `MAX_KEPT_HEADERS` kept
/// names, both from the count, before an item is read.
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

/// Any failure of the codec refuses the whole request.
fn malformed(_: DecodeError) -> WireRequestError {
    WireRequestError::Malformed
}

/// The header list: a count of at most `MAX_HEADERS`, then each name and value.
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

/// The kept names: a count of at most `MAX_KEPT_HEADERS`, then each name.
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
    /// The host, lower-cased in ASCII.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The port, as the `u32` on the wire; 1 to 65535 once the check passed.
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

    /// The headers, each its name and its value's bytes, in the request's order.
    pub fn headers(&self) -> &[(&'a str, &'a [u8])] {
        &self.headers
    }

    /// The response headers to keep, in the request's order: the reply carries one entry for
    /// each, in this order.
    pub fn kept(&self) -> &[&'a str] {
        &self.kept
    }

    /// The connect bound, in ms.
    pub fn connect_timeout_ms(&self) -> u32 {
        self.connect_timeout_ms
    }

    /// The whole-request deadline, in ms.
    pub fn deadline_ms(&self) -> u32 {
        self.deadline_ms
    }

    /// The largest response body, in bytes; also the request body's cap.
    pub fn max_body_bytes(&self) -> u32 {
        self.max_body_bytes
    }

    /// The body; an empty body differs from none.
    pub fn body(&self) -> Option<&'a [u8]> {
        self.body
    }
}

/// The method, the host's and the path's lengths, the counts and the body's length; never the
/// host, the path, a header or the body.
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
