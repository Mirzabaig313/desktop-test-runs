//! The limits of a request, a response, a message and a configuration, one named constant each.
//! The configuration check in `config/` applies the host and configuration limits, and the
//! request check in `request.rs` the request limits; the reply decoder in `wire/decode.rs` applies
//! `MAX_KEPT_VALUE_BYTES` and the request's body cap to a reply. On a platform half written in
//! Rust, `platform/` applies the request limits to a request read off the wire, and
//! `MAX_KEPT_VALUE_BYTES` and the request's body cap to the reply it writes.

/// The largest message either way: `MAX_BODY_BYTES` plus 64 KiB for the URL, the headers and the
/// framing. Kotlin twin `HttpsPlugin.MAX_MESSAGE_BYTES`.
///
/// `CHANNEL` sets it as the channel's message limit; a message over it is
/// `PluginError::TooLarge` and is not sent.
pub const MAX_MESSAGE_BYTES: usize = 33_619_968;

/// The largest request or response body, 32 MiB; a response over it is `HttpsError::TooLarge`,
/// counted after decompression, never trusting `Content-Length`. Kotlin twin
/// `HttpsPlugin.MAX_BODY_BYTES`.
///
/// It is also the cap of `HttpsConfig::max_body_bytes`.
pub const MAX_BODY_BYTES: usize = 33_554_432;

/// The connect bound when the configuration sets none: DNS, TCP and the TLS handshake.
///
/// The value of `HttpsConfig::default().connect_timeout_ms`, in ms.
pub const DEFAULT_CONNECT_TIMEOUT_MS: u32 = 10_000;

/// The longest connect bound an app may set. Kotlin twin `HttpsPlugin.MAX_CONNECT_TIMEOUT_MS`.
///
/// A `connect_timeout_ms` over it, or of 0, is `ConfigError::ConnectTimeout`.
pub const MAX_CONNECT_TIMEOUT_MS: u32 = 30_000;

/// The whole-request deadline when the configuration sets none, to the last byte of the body.
///
/// The value of `HttpsConfig::default().deadline_ms`, in ms.
pub const DEFAULT_DEADLINE_MS: u32 = 30_000;

/// The longest deadline an app may set. Kotlin twin `HttpsPlugin.MAX_DEADLINE_MS` (its
/// `readTimeout` cap).
///
/// A `deadline_ms` over it, or of 0, is `ConfigError::Deadline`; a request deadline over it, or
/// under 1 ms, is `RequestFault::Limits`.
pub const MAX_DEADLINE_MS: u32 = 300_000;

/// The most entries in an allowed-host list. Kotlin twin `HttpsPlugin.MAX_ALLOWED_HOSTS`.
///
/// A longer list is `ConfigError::TooManyHosts`.
pub const MAX_ALLOWED_HOSTS: usize = 16;

/// The longest URL. Kotlin twin `HttpsPlugin.MAX_URL_BYTES`.
///
/// A longer URL is `RequestFault::Url`.
pub const MAX_URL_BYTES: usize = 8_192;

/// The most request headers. Kotlin twin `HttpsPlugin.MAX_HEADERS`.
///
/// A request with more is `RequestFault::Header`.
pub const MAX_HEADERS: usize = 64;

/// The most bytes of request header names and values together. Kotlin twin
/// `HttpsPlugin.MAX_HEADER_BYTES`.
///
/// A request with more is `RequestFault::Header`.
pub const MAX_HEADER_BYTES: usize = 32_768;

/// The most response headers a request may ask for. Kotlin twin `HttpsPlugin.MAX_KEPT_HEADERS`.
///
/// A request that names more is `RequestFault::KeptHeader`.
pub const MAX_KEPT_HEADERS: usize = 8;

/// The longest value of a kept response header; a longer one is `HttpsError::Io`. Kotlin twin
/// `HttpsPlugin.MAX_KEPT_VALUE_BYTES`.
///
/// The platform half answers code 4 (`HttpsError::Io`) for a longer value; a reply that carries
/// one anyway is refused whole as `HttpsError::Malformed`.
pub const MAX_KEPT_VALUE_BYTES: usize = 1_024;

/// The longest host name, in bytes, as DNS allows it (RFC 1035, without the final dot).
pub(crate) const MAX_HOST_BYTES: usize = 253;

/// The longest label of a host name, in bytes (RFC 1035).
pub(crate) const MAX_LABEL_BYTES: usize = 63;

/// The longest name of a kept response header, in bytes. Kotlin twin
/// `RequestCheck.MAX_KEPT_NAME_BYTES`.
///
/// A request that keeps a longer name is `RequestFault::KeptHeader`.
pub const MAX_KEPT_NAME_BYTES: usize = 64;

/// The largest request message beside its body, in bytes: the version, the host at its cap with
/// its length, the port, the method, the path at `MAX_URL_BYTES` with its length, the headers'
/// count, two lengths a header and the header bytes at their cap, the kept names' count with a
/// length and `MAX_KEPT_NAME_BYTES` each, the three limits, and the body's framing.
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

/// The largest reply message beside its body, in bytes: the reply's framing, the kept list's
/// count, and each kept header's framing and its value at `MAX_KEPT_VALUE_BYTES`.
pub(crate) const REPLY_BESIDE_BODY_BYTES: usize =
    1 + 4 + 4 + MAX_KEPT_HEADERS * (1 + 4 + MAX_KEPT_VALUE_BYTES) + 4;

// A request or a reply with a full body fits the channel's limit.
const _: () = assert!(MAX_BODY_BYTES + REQUEST_BESIDE_BODY_BYTES <= MAX_MESSAGE_BYTES);
const _: () = assert!(MAX_BODY_BYTES + REPLY_BESIDE_BODY_BYTES <= MAX_MESSAGE_BYTES);
