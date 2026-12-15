//! The messages between this crate and a platform half, in the layouts of
//! `plugins/https/wire-vectors.txt`: the request this crate writes, here, and the reply it reads,
//! in `decode`, with the error codes a platform half answers in place of a reply.

use framebind_core::plugin::Writer;

use crate::limits::MAX_BODY_BYTES;
use crate::request::{Checked, Method};

mod decode;

#[cfg(fuzzing)]
pub(crate) use decode::decode_bytes;
pub(crate) use decode::decode_reply;

/// The one method of the channel: send a request and answer with the reply.
pub(crate) const SEND: u32 = 0;

/// The version byte that starts every message; a message of another version is refused.
const VERSION: u8 = 1;

// The platform half's error codes, the same for every half and listed in
// `plugins/https/wire-vectors.txt`; each answers a SEND in place of a reply. The bridge's own
// code, -1, and any other code map to `HttpsError::Io`.

/// DNS failed, the host refused the connection, or no route led to it: `HttpsError::Connect`.
pub(crate) const CODE_CONNECT: i32 = 1;

/// The connect bound or the deadline ran out: `HttpsError::Timeout`.
pub(crate) const CODE_TIMEOUT: i32 = 2;

/// The TLS handshake failed: `HttpsError::Tls`.
pub(crate) const CODE_TLS: i32 = 3;

/// The connection failed or was reset, during the connect step or after it, the response's status
/// is outside 100 to 599, a kept header value is over `MAX_KEPT_VALUE_BYTES` or holds a byte
/// outside printable ASCII and tab, or the half failed in another way: `HttpsError::Io`.
pub(crate) const CODE_IO: i32 = 4;

/// The response body is over the request's body cap: `HttpsError::TooLarge`.
pub(crate) const CODE_TOO_LARGE: i32 = 5;

/// The half refused the request before any I/O:
/// `HttpsError::Refused(RequestFault::PlatformHalf)`.
pub(crate) const CODE_REFUSED: i32 = 6;

/// The platform's HTTP stack is set up to store cookies or responses:
/// `HttpsError::PlatformStores`.
pub(crate) const CODE_PLATFORM_STORES: i32 = 7;

// The body cap goes on the wire as a `u32`.
const _: () = assert!(MAX_BODY_BYTES <= u32::MAX as usize);

/// The request of a SEND, as a platform half reads it. The writer is sensitive and unfinished,
/// so it wipes itself when it drops or grows. Its caller finishes it straight into the payload
/// of a `SEND` call on the sensitive channel, which wipes the bytes once delivered, so no other
/// copy of the encoded request exists.
///
/// Header values are written from their own bytes, never copied into a new `String`.
pub(crate) fn encode(request: &Checked<'_>) -> Writer {
    let mut w = Writer::sensitive();
    w.u8(VERSION)
        .str(request.host)
        .u32(u32::from(request.port))
        .u8(method_byte(request.method))
        .str(request.path);
    w.list_len(count(request.headers.len()));
    for (name, value) in request.headers {
        w.str(name).bytes(value.as_bytes());
    }
    w.list_len(count(request.kept.len()));
    for name in request.kept {
        w.str(name);
    }
    let max_body_bytes = u32::try_from(request.max_body_bytes)
        .expect("at most MAX_BODY_BYTES, checked by the configuration's check");
    w.u32(request.connect_timeout_ms)
        .u32(request.deadline_ms)
        .u32(max_body_bytes);
    match request.body {
        None => w.none(),
        Some(body) => w.some().bytes(body),
    };
    w
}

/// The method's byte on the wire.
fn method_byte(method: Method) -> u8 {
    match method {
        Method::Get => 0,
        Method::Post => 1,
        Method::Put => 2,
        Method::Patch => 3,
        Method::Delete => 4,
    }
}

/// A list's count on the wire.
fn count(len: usize) -> u32 {
    u32::try_from(len)
        .expect("at most MAX_HEADERS or MAX_KEPT_HEADERS, checked by the request's check")
}
