//! What a platform half written in Rust needs to serve [`CHANNEL`](crate::CHANNEL). An app does not
//! use it.
//!
//! [`accept`] turns a call's payload into the checked request to send. [`RunningCalls`] holds the
//! calls that run, [`check_concurrency`] checks how many may, [`ReplyWriter`] writes the reply, and
//! [`ErrorCode`] is the answer in place of one.
//!
//! The half reads every request as hostile input, as any crate of an app can write to the channel.
//! So the check repeats every check `Https::send` makes, against the half's own list and the
//! framework's caps. The Kotlin half implements the same contract on its own.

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

/// Why a platform half refuses a request before any connection. Every variant is answered with
/// [`ErrorCode::Refused`].
///
/// [`decode_request`] refuses with `Malformed`, `Header` or `KeptHeader`, and
/// [`WireRequest::check`] with the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WireRequestError {
    /// The message does not decode as a SEND request.
    Malformed,
    /// The host, in lower case, and the port are not one pair of the half's allowed hosts.
    Host,
    /// The path and query do not start with one `/`, hold a byte other than printable ASCII (space
    /// excluded), a `\` or a `#`, or have a dot segment (`.` or `..`, a dot also written `%2e`)
    /// before the query.
    Path,
    /// The URL the half would send is over [`MAX_URL_BYTES`](crate::MAX_URL_BYTES).
    Url,
    /// A request header is refused, or a body, even an empty one, has no `Content-Type`. The rules
    /// are those of [`RequestError::Header`](crate::RequestError::Header).
    Header,
    /// A kept header name is refused, by the rules of
    /// [`RequestError::KeptHeader`](crate::RequestError::KeptHeader).
    KeptHeader,
    /// The connect bound, the deadline or the body cap is 0 or over the framework's cap.
    Limits,
    /// There is a body, even an empty one, on a `GET`, or it is over the request's own cap.
    Body,
}

impl WireRequestError {
    /// The code a half answers the request with, always [`ErrorCode::Refused`].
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

/// Why a platform half answers an error code in place of the reply it was writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReplyError {
    /// The response's status is outside 100 to 599.
    Status,
    /// A kept header value is over [`MAX_KEPT_VALUE_BYTES`](crate::MAX_KEPT_VALUE_BYTES) or holds a
    /// byte outside printable ASCII and tab.
    KeptValue,
    /// The response body is over the request's cap.
    TooLarge,
}

impl ReplyError {
    /// The code a half answers the call with: [`ErrorCode::TooLarge`] for a body over its cap, else
    /// [`ErrorCode::Io`].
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
