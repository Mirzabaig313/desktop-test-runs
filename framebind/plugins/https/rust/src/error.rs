use std::fmt;

use framebind_core::plugin::PluginError;

use crate::wire::ErrorCode;

/// Why a configuration is refused. Its `Display` never holds the refused value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConfigError {
    /// The allowed-host list is empty.
    NoHost,
    /// The allowed-host list is over [`MAX_ALLOWED_HOSTS`](crate::MAX_ALLOWED_HOSTS).
    TooManyHosts,
    /// The allowed-host list holds an entry outside the grammar of
    /// [`HttpsConfig::allowed_hosts`](crate::HttpsConfig::allowed_hosts), or the same host and port
    /// twice (`host` and `host:443` are the same).
    BadHost,
    /// `HttpsConfig::connect_timeout_ms` is 0 or over
    /// [`MAX_CONNECT_TIMEOUT_MS`](crate::MAX_CONNECT_TIMEOUT_MS).
    ConnectTimeout,
    /// `HttpsConfig::deadline_ms` is 0 or over [`MAX_DEADLINE_MS`](crate::MAX_DEADLINE_MS).
    Deadline,
    /// `HttpsConfig::max_body_bytes` is 0 or over [`MAX_BODY_BYTES`](crate::MAX_BODY_BYTES).
    BodyLimit,
    /// A platform half's concurrency is outside 1 to
    /// [`MAX_CONCURRENCY`](crate::platform::MAX_CONCURRENCY).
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

/// Which part of a request was refused before any I/O. Its `Display` never holds the refused value.
///
/// The checks run in this order, and the first refusal wins: the URL (`Url`, `Host`, `Path`), the
/// request headers, the kept header names, the body, the presence of `Content-Type`, the deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RequestError {
    /// The URL is over [`MAX_URL_BYTES`](crate::MAX_URL_BYTES), does not start with `https://` in
    /// lower case, holds a `#` (a fragment), or holds an `@` before its path (user info).
    Url,
    /// The host and port are not in the allowed list, or are malformed.
    ///
    /// The host is compared in lower case. An IP literal is always refused. A URL with no port has
    /// port 443.
    Host,
    /// The path is refused.
    ///
    /// The path and query run from the first `/` after the host to the end of the URL. Refused are
    /// a URL with no path, a path that starts with `//`, a space, any other whitespace or control
    /// character, a `\`, a byte outside ASCII, and a dot segment: `.` or `..` before the query,
    /// each dot also written `%2e`. A URL parser can resolve a dot segment, so the path sent would
    /// differ from the path checked. A dot inside a segment (`/.well-known/`, `/a..b/`) or in the
    /// query is accepted.
    Path,
    /// A request header is refused, or a body, even an empty one, has no `Content-Type`.
    ///
    /// Refused are a name that is not an HTTP token (RFC 9110), a value with a byte outside
    /// printable ASCII and tab, a name given twice (ignoring case), more than
    /// [`MAX_HEADERS`](crate::MAX_HEADERS) headers or [`MAX_HEADER_BYTES`](crate::MAX_HEADER_BYTES)
    /// bytes of names and values, and the names `Host`, `Content-Length`, `Transfer-Encoding`,
    /// `Connection` and `Expect`.
    ///
    /// `Expect` is refused because libcurl, the platform's stack on Linux, answers a server's 417
    /// to it by sending the request again with its body.
    Header,
    /// A kept header name is refused: it is not an HTTP token of at most
    /// [`MAX_KEPT_NAME_BYTES`](crate::MAX_KEPT_NAME_BYTES), it is given twice (ignoring case), or
    /// there are more than [`MAX_KEPT_HEADERS`](crate::MAX_KEPT_HEADERS).
    KeptHeader,
    /// The body is over `HttpsConfig::max_body_bytes`, or there is one, even an empty one, on a
    /// `GET`.
    Body,
    /// The request's deadline is under 1 ms or over [`MAX_DEADLINE_MS`](crate::MAX_DEADLINE_MS).
    Limits,
    /// The platform half refused the request.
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

/// Why a request got no complete answer. Its `Display` never holds a part of the request or the
/// reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum HttpsError {
    /// The request was refused before any I/O, by this crate's checks or by the platform half.
    /// Nothing was sent.
    Refused(RequestError),
    /// DNS failed, the host refused the connection, or no route led to it.
    ///
    /// Any other failure of the connect step that is not a timeout or a TLS failure, a reset
    /// included, is `Io`, as the platform can already have sent the request headers.
    Connect,
    /// A queue on the way to the plugin was full. Nothing was sent.
    Busy,
    /// The connect bound or the deadline ran out. The request may have reached the server.
    Timeout,
    /// The TLS handshake failed, for example because of an untrusted certificate.
    Tls,
    /// The platform's HTTP stack is set up to store cookies or responses, so the call was refused
    /// before any I/O. On Android that is a process-wide cookie handler or response cache.
    PlatformStores,
    /// The connection failed or was reset, or the platform half failed in another way. The request
    /// may have reached the server.
    ///
    /// A response is also refused this way when its status is outside 100 to 599, or a kept header
    /// value is over [`MAX_KEPT_VALUE_BYTES`](crate::MAX_KEPT_VALUE_BYTES) or holds a byte outside
    /// printable ASCII and tab.
    Io,
    /// The response body is over the cap. It is not truncated.
    TooLarge,
    /// The platform half's reply does not decode. It is wiped.
    Malformed,
    /// The halves disagree on a method or a message: they are of different versions.
    Mismatch,
    /// The caller's token was cancelled. The request may have reached the server.
    Cancelled,
    /// The host went away before the call was sent or answered.
    Closed,
    /// No platform half is registered on the channel.
    Unavailable,
}

impl HttpsError {
    /// The message of a platform half's error is never read. Only its code decides.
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
            // `PluginError` is `#[non_exhaustive]`.
            _ => HttpsError::Io,
        }
    }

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
