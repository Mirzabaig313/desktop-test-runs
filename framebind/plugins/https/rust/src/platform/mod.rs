//! What a platform half written in Rust needs to serve the channel: the step from a call's payload
//! to the checked request it sends ([`accept`] with [`AllowedHosts`], a [`TaskSpec`]), which is the
//! request reader ([`decode_request`]) and its check ([`WireRequest::check`]); the table of the
//! calls it runs ([`RunningCalls`]) and how many at once ([`check_concurrency`]); the reply writer
//! ([`ReplyWriter`]); the error codes it answers in place of a reply ([`ErrorCode`]) and the
//! channel's one method ([`SEND`]). An app does not call these: it sends with `Https::send`, and
//! these are for the half on the other side of [`CHANNEL`](crate::CHANNEL).
//!
//! The half reads every request as hostile input, since any crate of an app can write to the
//! channel: a request that does not decode, or that fails the check, is answered
//! [`ErrorCode::Refused`] before any connection. The check repeats every check `Https::send`
//! makes, against the half's own list and the framework's caps, with the same predicates. Each
//! item names its Kotlin twin, the Android half's, which implements the same contract on its
//! own; `plugins/https/wire-vectors.txt` holds both to it.

use std::fmt;

mod check;
mod pieces;
mod reader;
mod reply;
mod running;
mod task;

pub use crate::config::AllowedHosts;
pub use crate::wire::{ErrorCode, SEND};
pub use reader::{WireRequest, decode_request};
pub use reply::ReplyWriter;
pub use running::{
    DEFAULT_CONCURRENCY, MAX_CONCURRENCY, RunningCall, RunningCalls, check_concurrency,
};
pub use task::{Accepted, RequestBody, TaskSpec, accept};

/// Why a platform half refuses a request before any connection; every variant is answered
/// [`ErrorCode::Refused`]. Kotlin twin `RequestRefusal`.
///
/// [`decode_request`] refuses with `Malformed`, `Header` or `KeptHeader`; [`WireRequest::check`]
/// with the others, in the order of their checks: the host and port, the path, the URL's
/// length, the headers, the kept names, the limits, the body, and last a body with no
/// `Content-Type` (`Header`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WireRequestError {
    /// The message is not a SEND request of the layout: a version other than 1, a method byte
    /// above 4, a message that ends early, holds text that is not UTF-8 or a count longer than
    /// the bytes left, or has a byte after the body.
    Malformed,
    /// The host, lower-cased in ASCII, and the port are not one pair of the half's allowed
    /// hosts. The port is compared as the `u32` the wire carries.
    Host,
    /// The path and query do not start with one `/`, hold a byte other than printable ASCII
    /// (space excluded), a `\` or a `#`, or have a dot segment (`.` or `..`, a dot also written
    /// `%2e`) before the query.
    Path,
    /// The URL the half sends, [`WireRequest::url`], is over `MAX_URL_BYTES`.
    Url,
    /// A request header, or a body with no `Content-Type`.
    ///
    /// More than `MAX_HEADERS` headers (refused from the count, before a header is read), more
    /// than `MAX_HEADER_BYTES` of names and values together, a name that is not an HTTP token,
    /// a value with a byte outside printable ASCII and tab, a name given twice (ASCII
    /// case-insensitive), `Host`, `Content-Length`, `Transfer-Encoding`, `Connection` or
    /// `Expect` (a server's 417 to it makes libcurl send the request again with its body); or a
    /// body, an empty one included, with no `Content-Type` header.
    Header,
    /// More than `MAX_KEPT_HEADERS` kept names (refused from the count), a name that is not an
    /// HTTP token of at most `MAX_KEPT_NAME_BYTES`, or a name given twice (ASCII
    /// case-insensitive).
    KeptHeader,
    /// The connect bound, the deadline or the body cap is 0 or over its cap:
    /// `MAX_CONNECT_TIMEOUT_MS`, `MAX_DEADLINE_MS` and `MAX_BODY_BYTES`.
    Limits,
    /// A body on a `GET`, an empty one included, or a body over the request's own cap.
    Body,
}

impl WireRequestError {
    /// The code a half answers the request with: [`ErrorCode::Refused`] for every refusal.
    pub fn error_code(self) -> ErrorCode {
        ErrorCode::Refused
    }
}

impl fmt::Display for WireRequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            WireRequestError::Malformed => "the request does not decode",
            WireRequestError::Host => "the request's host or port is not in the allowed list",
            WireRequestError::Path => "the request's path is refused",
            WireRequestError::Url => "the request's URL is over its cap",
            WireRequestError::Header => {
                "a request header is refused, or a body has no Content-Type"
            }
            WireRequestError::KeptHeader => "a kept header name is refused",
            WireRequestError::Limits => "a limit of the request is 0 or over its cap",
            WireRequestError::Body => "the body is over its cap or on a GET",
        })
    }
}

impl std::error::Error for WireRequestError {}

/// Why a platform half answers an error code in place of the reply it was writing. Kotlin twin:
/// the checks of `Connector` and `ReplyBuffer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReplyError {
    /// The response's status is outside 100 to 599: [`ErrorCode::Io`].
    Status,
    /// A kept header value is over `MAX_KEPT_VALUE_BYTES` or holds a byte outside printable
    /// ASCII and tab: [`ErrorCode::Io`].
    KeptValue,
    /// The response body is over the request's cap: [`ErrorCode::TooLarge`].
    TooLarge,
}

impl ReplyError {
    /// The code a half answers the call with.
    pub fn error_code(self) -> ErrorCode {
        match self {
            ReplyError::Status | ReplyError::KeptValue => ErrorCode::Io,
            ReplyError::TooLarge => ErrorCode::TooLarge,
        }
    }
}

impl fmt::Display for ReplyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ReplyError::Status => "the response's status is outside 100 to 599",
            ReplyError::KeptValue => "a kept header value is over its cap or holds a refused byte",
            ReplyError::TooLarge => "the response body is over its cap",
        })
    }
}

impl std::error::Error for ReplyError {}
