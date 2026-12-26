//! The errors of the plugin. Each `Display` is a fixed sentence that never holds the value that
//! was refused (guideline 43, rule 7).

use std::fmt;

use framebind_core::plugin::PluginError;

use crate::wire::ErrorCode;

/// Why a configuration is refused; its variants below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConfigError {
    /// The allowed-host list is empty.
    NoHost,
    /// The allowed-host list is over `MAX_ALLOWED_HOSTS`.
    TooManyHosts,
    /// The allowed-host list holds an entry that is not `host` or `host:port`.
    ///
    /// That is an entry with a label outside 1 to 63 bytes of lower-case ASCII letters, digits
    /// and `-` (with no `-` at either end), a host over 253 bytes (both bounds from RFC 1035), an
    /// IP literal (a last label of digits only, or `0x` and hex digits only), a port outside 1 to
    /// 65535 (a TCP port is 16 bits) or with a leading zero or a sign, or the same host and port
    /// as an earlier entry (`host` and `host:443` are the same).
    BadHost,
    /// `HttpsConfig::connect_timeout_ms` is 0 or over its cap, `MAX_CONNECT_TIMEOUT_MS`.
    ConnectTimeout,
    /// `HttpsConfig::deadline_ms` is 0 or over its cap, `MAX_DEADLINE_MS`.
    Deadline,
    /// `HttpsConfig::max_body_bytes` is 0 or over its cap, `MAX_BODY_BYTES`.
    BodyLimit,
    /// A platform half's concurrency is outside 1 to `framebind_core::plugin::MAX_HALF_THREADS`
    /// (8): the Apple half's `HttpsHalf::new` refuses it, as the Kotlin half's constructor does.
    Concurrency,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ConfigError::NoHost => "the allowed-host list is empty",
            ConfigError::TooManyHosts => "the allowed-host list has too many entries",
            ConfigError::BadHost => "an allowed-host entry is not a host or host:port",
            ConfigError::ConnectTimeout => "the connect timeout is 0 or over its cap",
            ConfigError::Deadline => "the deadline is 0 or over its cap",
            ConfigError::BodyLimit => "the body limit is 0 or over its cap",
            ConfigError::Concurrency => "the concurrency is not 1 to 8",
        })
    }
}

impl std::error::Error for ConfigError {}

/// Which part of a request was refused before any I/O; its variants below.
///
/// The checks run in this order and the first refusal wins: the URL (`Url`, `Host`, `Path`),
/// the request headers, the kept header names, the body, the presence of `Content-Type`, the
/// deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RequestError {
    /// The URL's form.
    ///
    /// That is a URL over `MAX_URL_BYTES`, one that does not start with `https://` in lower
    /// case, one with a `#` anywhere (a fragment), or one with an `@` before its path (user
    /// info).
    Url,
    /// A host or port outside the allowed list.
    ///
    /// The host is compared in lower case. A host that is not a DNS name of the allowed-host
    /// grammar (an IP literal included), a malformed port, and a (host, port) pair that no
    /// entry names (a URL with no port has port 443) are refused alike.
    Host,
    /// The path.
    ///
    /// The path and query run from the first `/` after the host to the end of the URL. It is
    /// refused when the URL has none (the host is followed by nothing or by `?`), when it
    /// starts with `//`, when it holds a space, any other whitespace or control character, a
    /// `\` or a byte outside ASCII, or when a segment of the path (the part before any `?`) is
    /// a dot segment: `.` or `..`, written plainly or with `%2e` for a dot in either case
    /// (`%2e`, `%2E%2E`, `.%2e`, `%2E.`). A URL parser can resolve a dot segment, so the path
    /// sent would differ from the path checked; a dot inside a segment (`/.well-known/`,
    /// `/a..b/`) or in the query is accepted.
    Path,
    /// A request header, or a body with no `Content-Type`.
    ///
    /// A name that is not an HTTP token (RFC 9110), a value with a byte outside printable ASCII
    /// and tab, a name given twice (ASCII case-insensitive), `Host`, `Content-Length`,
    /// `Transfer-Encoding`, `Connection` or `Expect`, more than `MAX_HEADERS` headers or more than
    /// `MAX_HEADER_BYTES` bytes of names and values together; or a body, an empty one
    /// included, with no `Content-Type` header.
    ///
    /// `Expect` is refused because a server's 417 to it makes libcurl, the platform's stack on
    /// Linux, send the request again with its body.
    Header,
    /// A kept header name.
    ///
    /// A name that is not an HTTP token of at most `MAX_KEPT_NAME_BYTES`, a name given twice
    /// (ASCII case-insensitive), or more than `MAX_KEPT_HEADERS` names.
    KeptHeader,
    /// A body over the cap or on a `GET`.
    ///
    /// The cap is `HttpsConfig::max_body_bytes`. Any body on a `GET` is refused, an empty one
    /// included.
    Body,
    /// A deadline of 0 or over its cap.
    ///
    /// The request's deadline in whole milliseconds (`Duration::as_millis`, which truncates)
    /// is 0 or over `MAX_DEADLINE_MS`.
    Limits,
    /// The platform half refused the request (code 6).
    PlatformHalf,
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RequestError::Url => "the URL is not an https URL of the accepted form",
            RequestError::Host => "the URL's host or port is not in the allowed list",
            RequestError::Path => "the URL's path is refused",
            RequestError::Header => "a request header is refused, or a body has no Content-Type",
            RequestError::KeptHeader => "a kept header name is refused",
            RequestError::Body => "the body is over its cap or on a GET",
            RequestError::Limits => "the deadline is 0 or over its cap",
            RequestError::PlatformHalf => "the platform half refused the request",
        })
    }
}

impl std::error::Error for RequestError {}

/// Why a request got no complete answer; its variants below.
///
/// What the channel or the platform half answers maps to one variant each: the platform half's
/// error codes and the channel's `PluginError`s as the variants' docs say, any other code or
/// error to `Io`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HttpsError {
    /// The request was refused before any I/O, by this crate's checks or by the platform half;
    /// nothing was sent.
    ///
    /// The platform half's refusal (code 6) is `RequestError::PlatformHalf`.
    Refused(RequestError),
    /// DNS failed, the host refused the connection, or no route led to it.
    ///
    /// The platform half's code 1. Any other failure of the platform's connect step that is not
    /// a timeout or a TLS failure, a reset included, is `Io`: that step (on Android
    /// `HttpsURLConnection.connect()`) can already have sent the request headers.
    Connect,
    /// A queue on the way to the plugin was full; the call never reached it and nothing was
    /// sent.
    ///
    /// The channel's `PluginError::Busy`.
    Busy,
    /// The connect bound or the deadline ran out; the request may have reached the server.
    ///
    /// The platform half's code 2, or the channel's `PluginError::TimedOut`.
    Timeout,
    /// The TLS handshake failed, an untrusted certificate included.
    ///
    /// The platform half's code 3.
    Tls,
    /// The platform's HTTP stack is set up to store cookies or responses (on Android, a
    /// process-wide cookie handler or response cache), so the call was refused before any I/O.
    ///
    /// The platform half's code 7.
    PlatformStores,
    /// The connection failed or was reset, during the connect step or after it, the response's
    /// status is outside 100 to 599, a kept header value is over `MAX_KEPT_VALUE_BYTES` or
    /// holds a byte outside printable ASCII and tab, or the platform half failed in another
    /// way; the request may have reached the server.
    ///
    /// The platform half's code 4, any code outside 1 to 7 (the bridge's -1 included), and any
    /// `PluginError` the other variants do not name.
    Io,
    /// The response body is over the cap; it is not truncated.
    ///
    /// The platform half's code 5, or the channel's `PluginError::TooLarge`.
    TooLarge,
    /// The reply does not decode; it is wiped.
    Malformed,
    /// The halves disagree on a method or a message: they are of different versions.
    ///
    /// The channel's `PluginError::UnknownMethod` or `PluginError::BadMessage`.
    Mismatch,
    /// The caller's token was cancelled; the request may have reached the server.
    ///
    /// The channel's `PluginError::Cancelled`.
    Cancelled,
    /// The host went away with the call pending or before it was sent.
    ///
    /// The channel's `PluginError::HostGone`.
    Closed,
    /// No platform half is registered on the channel: the app did not list one, or its
    /// platform has none.
    ///
    /// The channel's `PluginError::Missing`.
    Unavailable,
}

impl HttpsError {
    /// What the channel answered in place of a reply, as an `HttpsError`. A platform half's
    /// message is never read: it is the half's, and only the code decides.
    pub(crate) fn from_plugin(error: PluginError) -> HttpsError {
        match error {
            PluginError::Plugin { code, .. } => HttpsError::from_code(code),
            PluginError::Busy => HttpsError::Busy,
            PluginError::TimedOut => HttpsError::Timeout,
            PluginError::TooLarge => HttpsError::TooLarge,
            PluginError::Cancelled => HttpsError::Cancelled,
            PluginError::HostGone => HttpsError::Closed,
            PluginError::Missing => HttpsError::Unavailable,
            PluginError::UnknownMethod | PluginError::BadMessage => HttpsError::Mismatch,
            // `PluginError` is `#[non_exhaustive]`: an error added to it later is a failure
            // this crate does not know.
            _ => HttpsError::Io,
        }
    }

    /// A platform half's error code, read as its `ErrorCode`; any code outside 1 to 7 is `Io`.
    fn from_code(code: i32) -> HttpsError {
        let Some(code) = ErrorCode::from_code(code) else {
            return HttpsError::Io;
        };
        match code {
            ErrorCode::Connect => HttpsError::Connect,
            ErrorCode::Timeout => HttpsError::Timeout,
            ErrorCode::Tls => HttpsError::Tls,
            ErrorCode::Io => HttpsError::Io,
            ErrorCode::TooLarge => HttpsError::TooLarge,
            ErrorCode::Refused => HttpsError::Refused(RequestError::PlatformHalf),
            ErrorCode::PlatformStores => HttpsError::PlatformStores,
        }
    }
}

impl fmt::Display for HttpsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            HttpsError::Refused(_) => "the request was refused before any I/O",
            HttpsError::Connect => "the connection could not be made",
            HttpsError::Busy => "a queue to the plugin was full",
            HttpsError::Timeout => "the connect bound or the deadline ran out",
            HttpsError::Tls => "the TLS handshake failed",
            HttpsError::PlatformStores => "the platform's HTTP stack stores cookies or responses",
            HttpsError::Io => "the request failed mid-way",
            HttpsError::TooLarge => "the response body is over its cap",
            HttpsError::Malformed => "the reply does not decode",
            HttpsError::Mismatch => "the plugin's halves are of different versions",
            HttpsError::Cancelled => "the request was cancelled",
            HttpsError::Closed => "the plugin host went away",
            HttpsError::Unavailable => "no platform half is registered for the plugin",
        })
    }
}

impl std::error::Error for HttpsError {}
