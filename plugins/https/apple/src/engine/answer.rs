//! What a call answers once its task ended. Only the URL system's error code is read, never its
//! description or user info, which hold the failing URL.

use framebind_plugin_https::platform::ErrorCode;

use super::events::{Reason, TaskEnd};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Reply,
    Error(ErrorCode),
    /// Rust cancelled the call or the host closed, so the bridge answered it already.
    Nothing,
}

/// `answered` says whether the reply is a challenge's answer.
///
/// A recorded reason decides whatever the end was, as the half's own cancels end the task with the
/// cancel code. Without one, a challenge's answer is expected to end with the cancel code, and any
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

/// `NSURLError.h`: cannot find or connect to the host, the DNS lookup failed, not connected,
/// roaming off, a call active, data not allowed.
const CONNECT_CODES: [i64; 7] = [-1003, -1004, -1006, -1009, -1018, -1019, -1020];

/// `NSURLErrorCancelled`.
const CANCELLED: i64 = -999;

/// `NSURLErrorTimedOut`.
const TIMED_OUT: i64 = -1001;

/// `NSURLError.h`: the handshake failed, a bad date, an untrusted or unknown root, a certificate
/// before its start date, a client certificate refused or required, and App Transport Security's
/// refusal.
const TLS_CODES: [i64; 8] = [-1200, -1201, -1202, -1203, -1204, -1205, -1206, -1022];

/// The code for an error of `NSURLErrorDomain` with no reason recorded. A cancel code here is a
/// cancel from outside the half, as every cancel of its own records a reason.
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
