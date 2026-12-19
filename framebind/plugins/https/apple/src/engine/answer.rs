//! The answer to a finished task: one function over how the task ended and the reason the half
//! recorded, which reads only the URL system's error code, never its description or its user
//! info, which hold the failing URL.

use framebind_plugin_https::platform::ErrorCode;

use super::events::{Reason, TaskEnd};

/// What a call answers once its task ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The reply the half built.
    Reply,
    /// The error code, in place of a reply.
    Error(ErrorCode),
    /// Nothing: Rust cancelled the call or the host closed, so the bridge answered it already.
    Nothing,
}

/// The answer to a task that ended with `end`, after the half recorded `reason`, if any, and
/// whether its reply is a challenge's answer (`answered`). A recorded reason decides when there
/// is one, whatever the end, since the half's own cancels end the task with the cancel code.
/// Else a challenge's answer takes the cancel code its cancelled challenge ends with, and any
/// other end's code decides.
pub(crate) fn verdict(end: TaskEnd, reason: Option<Reason>, answered: bool) -> Verdict {
    match (reason, end) {
        (Some(Reason::CancelledByRust | Reason::Closed), _) => Verdict::Nothing,
        (Some(Reason::TooLarge), _) => Verdict::Error(ErrorCode::TooLarge),
        (Some(Reason::BadResponse | Reason::Failed), _) => Verdict::Error(ErrorCode::Io),
        (None, TaskEnd::Finished) => Verdict::Reply,
        (None, TaskEnd::UrlError(CANCELLED)) if answered => Verdict::Reply,
        (None, TaskEnd::UrlError(code)) => Verdict::Error(code_of(code)),
        (None, TaskEnd::OtherError) => Verdict::Error(ErrorCode::Io),
    }
}

/// The URL system's codes (`NSURLError.h`) of a failure to reach the host: cannot find or
/// connect to it, the DNS lookup failed, not connected, roaming off, a call active, data not
/// allowed.
const CONNECT_CODES: [i64; 7] = [-1003, -1004, -1006, -1009, -1018, -1019, -1020];

/// The URL system's code of a cancelled task (`NSURLErrorCancelled`).
const CANCELLED: i64 = -999;

/// The URL system's code of a request whose idle bound ran out.
const TIMED_OUT: i64 = -1001;

/// The URL system's codes of a failed secure connection: the handshake, a bad date, an
/// untrusted or unknown root, a certificate before its start date, a client certificate refused or
/// required, and App Transport Security's refusal.
const TLS_CODES: [i64; 8] = [-1200, -1201, -1202, -1203, -1204, -1205, -1206, -1022];

/// The wire's code for an error of the URL system's domain with no reason recorded. Every
/// other code is `Io`: a lost connection, a bad or undecodable response, a request too large,
/// too many redirects, an authentication failure, an unknown error, and the cancel code, which
/// with no reason is a cancel from outside the half, since every cancel of its own records one.
fn code_of(code: i64) -> ErrorCode {
    if CONNECT_CODES.contains(&code) {
        ErrorCode::Connect
    } else if code == TIMED_OUT {
        ErrorCode::Timeout
    } else if TLS_CODES.contains(&code) {
        ErrorCode::Tls
    } else {
        ErrorCode::Io
    }
}
