//! The limits of a request, a response, a message and a configuration. The Kotlin half has the same
//! constants.

/// The largest message either way: [`MAX_BODY_BYTES`] plus 64 KiB for the URL, the headers and the
/// framing.
pub const MAX_MESSAGE_BYTES: usize = 33_619_968;

/// The largest request or response body, 32 MiB, and the cap of `HttpsConfig::max_body_bytes`. A
/// response is counted after decompression, and its `Content-Length` is never trusted.
pub const MAX_BODY_BYTES: usize = 33_554_432;

/// The default bound of the connect step, in ms: DNS, TCP and the TLS handshake.
pub const DEFAULT_CONNECT_TIMEOUT_MS: u32 = 10_000;

/// The longest connect bound an app may set, in ms.
pub const MAX_CONNECT_TIMEOUT_MS: u32 = 30_000;

/// The default deadline of a whole request, in ms, to the last byte of the body.
pub const DEFAULT_DEADLINE_MS: u32 = 30_000;

/// The longest deadline an app or a request may set, in ms.
pub const MAX_DEADLINE_MS: u32 = 300_000;

/// The most entries in an allowed-host list.
pub const MAX_ALLOWED_HOSTS: usize = 16;

/// The longest URL, in bytes.
pub const MAX_URL_BYTES: usize = 8_192;

/// The most request headers.
pub const MAX_HEADERS: usize = 64;

/// The most bytes of request header names and values together.
pub const MAX_HEADER_BYTES: usize = 32_768;

/// The most response headers a request may ask for.
pub const MAX_KEPT_HEADERS: usize = 8;

/// The longest value of a kept response header, in bytes. A longer one is `HttpsError::Io`.
pub const MAX_KEPT_VALUE_BYTES: usize = 1_024;

/// As DNS allows it, without the final dot (RFC 1035).
pub(crate) const MAX_HOST_BYTES: usize = 253;

/// RFC 1035.
pub(crate) const MAX_LABEL_BYTES: usize = 63;

/// The longest name of a kept response header, in bytes.
pub const MAX_KEPT_NAME_BYTES: usize = 64;

/// The version, the host, the port, the method, the path, the headers with their count, the kept
/// names with their count, the three limits, and the body's framing, each with its length.
pub(crate) const REQUEST_BESIDE_BODY_BYTES: usize = 1
    + 4
    + MAX_HOST_BYTES
    + 4
    + 1
    + 4
    + MAX_URL_BYTES
    + 4
    + MAX_HEADERS * 8
    + MAX_HEADER_BYTES
    + 4
    + MAX_KEPT_HEADERS * (4 + MAX_KEPT_NAME_BYTES)
    + 12
    + 1
    + 4;

/// The version, the status, the kept values with their count, and the body's length.
pub(crate) const REPLY_BESIDE_BODY_BYTES: usize =
    1 + 4 + 4 + MAX_KEPT_HEADERS * (1 + 4 + MAX_KEPT_VALUE_BYTES) + 4;

// A request or a reply with a full body fits the channel's limit.
const _: () = assert!(MAX_BODY_BYTES + REQUEST_BESIDE_BODY_BYTES <= MAX_MESSAGE_BYTES);
const _: () = assert!(MAX_BODY_BYTES + REPLY_BESIDE_BODY_BYTES <= MAX_MESSAGE_BYTES);
