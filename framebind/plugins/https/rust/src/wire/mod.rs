//! The messages between this crate and a platform half, in the layouts of
//! `plugins/https/wire-vectors.txt`: the request this crate writes, here, and the reply it reads,
//! in `decode`, with the error codes a platform half answers in place of a reply.

use framebind_core::plugin::{PluginError, Writer};

use crate::limits::MAX_BODY_BYTES;
use crate::request::{Checked, Method};

mod decode;

#[cfg(any(fuzzing, test))]
pub(crate) use decode::decode_bytes;
pub(crate) use decode::{MAX_STATUS, MIN_STATUS, decode_reply};

/// The one method of the channel: send a request and answer with the reply. A platform half
/// answers any other method as unknown. Kotlin twin `HttpsPlugin.SEND`.
pub const SEND: u32 = 0;

/// The version byte that starts every message; a message of another version is refused.
pub(crate) const VERSION: u8 = 1;

/// The error codes a platform half answers a SEND with in place of a reply, the same for every
/// half and listed in `plugins/https/wire-vectors.txt`. `HttpsError` reads each as the variant
/// its doc names; the bridge's own code, -1, and any other code are `HttpsError::Io`. Kotlin
/// twin `HttpsErrorCode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorCode {
    /// Code 1: DNS failed, the host refused the connection, or no route led to it.
    /// `HttpsError::Connect`.
    Connect,
    /// Code 2: the connect bound or the deadline ran out. `HttpsError::Timeout`.
    Timeout,
    /// Code 3: the TLS handshake failed, an untrusted certificate included. `HttpsError::Tls`.
    Tls,
    /// Code 4: the connection failed or was reset, during the connect step or after it, the
    /// response's status is outside 100 to 599, a kept header value is over
    /// `MAX_KEPT_VALUE_BYTES` or holds a byte outside printable ASCII and tab, or the half
    /// failed in another way. `HttpsError::Io`.
    Io,
    /// Code 5: the response body is over the request's body cap. `HttpsError::TooLarge`.
    TooLarge,
    /// Code 6: the half refused the request before any I/O.
    /// `HttpsError::Refused(RequestError::PlatformHalf)`.
    Refused,
    /// Code 7: the platform's HTTP stack is set up to store cookies or responses.
    /// `HttpsError::PlatformStores`.
    PlatformStores,
}

impl ErrorCode {
    /// The number on the wire, 1 to 7.
    pub fn code(self) -> i32 {
        match self {
            ErrorCode::Connect => 1,
            ErrorCode::Timeout => 2,
            ErrorCode::Tls => 3,
            ErrorCode::Io => 4,
            ErrorCode::TooLarge => 5,
            ErrorCode::Refused => 6,
            ErrorCode::PlatformStores => 7,
        }
    }

    /// The fixed English sentence the half answers with the code; it never holds a URL, a
    /// header or a body, and the Rust half never reads it.
    pub fn message(self) -> &'static str {
        match self {
            ErrorCode::Connect => "connect failed",
            ErrorCode::Timeout => "timed out",
            ErrorCode::Tls => "TLS failed",
            ErrorCode::Io => "I/O failed",
            ErrorCode::TooLarge => "response too large",
            ErrorCode::Refused => "request refused",
            ErrorCode::PlatformStores => "the platform stores cookies or responses",
        }
    }

    /// The code numbered `code`, or `None` for a number outside 1 to 7.
    pub(crate) fn from_code(code: i32) -> Option<ErrorCode> {
        [
            ErrorCode::Connect,
            ErrorCode::Timeout,
            ErrorCode::Tls,
            ErrorCode::Io,
            ErrorCode::TooLarge,
            ErrorCode::Refused,
            ErrorCode::PlatformStores,
        ]
        .into_iter()
        .find(|known| known.code() == code)
    }
}

/// What a half answers a call with in place of a reply: the code and its fixed sentence.
impl From<ErrorCode> for PluginError {
    fn from(code: ErrorCode) -> PluginError {
        PluginError::Plugin {
            code: code.code(),
            message: code.message().to_owned(),
        }
    }
}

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

/// The method of a wire byte, or `None` for a byte above 4.
pub(crate) fn method_of_byte(byte: u8) -> Option<Method> {
    [
        Method::Get,
        Method::Post,
        Method::Put,
        Method::Patch,
        Method::Delete,
    ]
    .into_iter()
    .find(|method| method_byte(*method) == byte)
}

/// A list's count on the wire.
fn count(len: usize) -> u32 {
    u32::try_from(len)
        .expect("at most MAX_HEADERS or MAX_KEPT_HEADERS, checked by the request's check")
}
