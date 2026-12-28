//! The messages between this crate and a platform half, in the layouts of
//! `plugins/https/wire-vectors.txt`.

use framebind_core::plugin::{PluginError, Writer};

use crate::limits::MAX_BODY_BYTES;
use crate::request::{Checked, Method};

mod decode;

#[cfg(any(fuzzing, test))]
pub(crate) use decode::decode_bytes;
pub(crate) use decode::{MAX_STATUS, MIN_STATUS, decode_reply};

/// The one method of the channel: send a request and answer with the reply. A platform half answers
/// any other method as unknown.
pub const SEND: u32 = 0;

/// The first byte of every message. Another version is refused.
pub(crate) const VERSION: u8 = 1;

/// The error codes a platform half answers a [`SEND`] with in place of a reply. The app reads each
/// as the [`HttpsError`](crate::HttpsError) of the same name, and any other code as
/// `HttpsError::Io`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorCode {
    /// Code 1: DNS failed, the host refused the connection, or no route led to it.
    Connect,
    /// Code 2: the connect bound or the deadline ran out.
    Timeout,
    /// Code 3: the TLS handshake failed, for example because of an untrusted certificate.
    Tls,
    /// Code 4: the connection failed or was reset, during the connect step or after it, or the half
    /// failed in another way. Also for a status outside 100 to 599 and a refused kept header value.
    Io,
    /// Code 5: the response body is over the request's body cap.
    TooLarge,
    /// Code 6: the half refused the request before any I/O. The app reads
    /// [`RequestError::PlatformHalf`](crate::RequestError::PlatformHalf).
    Refused,
    /// Code 7: the platform's HTTP stack is set up to store cookies or responses.
    PlatformStores,
}

impl ErrorCode {
    /// The number in the message, 1 to 7.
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

    /// The fixed English sentence the half answers with the code. It never holds a URL, a header or
    /// a body, and the Rust half never reads it.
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

impl From<ErrorCode> for PluginError {
    fn from(code: ErrorCode) -> PluginError {
        PluginError::Plugin {
            code: code.code(),
            message: code.message().to_owned(),
        }
    }
}

// The body cap is a `u32` in the message.
const _: () = assert!(MAX_BODY_BYTES <= u32::MAX as usize);

/// Encodes a SEND request. The writer wipes itself when it drops or grows. Finish it straight into
/// the payload of a `SEND` call on the sensitive channel, which wipes the bytes once delivered, so
/// that no other copy of the encoded request exists.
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

fn method_byte(method: Method) -> u8 {
    match method {
        Method::Get => 0,
        Method::Post => 1,
        Method::Put => 2,
        Method::Patch => 3,
        Method::Delete => 4,
    }
}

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

fn count(len: usize) -> u32 {
    u32::try_from(len)
        .expect("at most MAX_HEADERS or MAX_KEPT_HEADERS, checked by the request's check")
}
