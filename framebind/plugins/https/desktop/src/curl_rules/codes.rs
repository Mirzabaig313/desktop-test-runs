//! What a `CURLcode` means on the wire.

use framebind_plugin_https::platform::ErrorCode;

/// `CURLE_OK`; every number here is from `curl/curl.h` (`CURLcode`, 8.14.1, lines 519 to 649).
pub(crate) const OK: i32 = 0;

/// `CURLE_COULDNT_RESOLVE_PROXY`, `CURLE_COULDNT_RESOLVE_HOST` and `CURLE_COULDNT_CONNECT`.
const CONNECT: [i32; 3] = [5, 6, 7];

/// `CURLE_OPERATION_TIMEDOUT`: the connect bound or the deadline.
const TIMED_OUT: i32 = 28;

/// Every code of a failed secure connection: `CURLE_SSL_CONNECT_ERROR` (35),
/// `CURLE_SSL_ENGINE_NOTFOUND` (53), `CURLE_SSL_ENGINE_SETFAILED` (54), `CURLE_SSL_CERTPROBLEM`
/// (58), `CURLE_SSL_CIPHER` (59), `CURLE_PEER_FAILED_VERIFICATION` (60), `CURLE_USE_SSL_FAILED`
/// (64), `CURLE_SSL_ENGINE_INITFAILED` (66), `CURLE_SSL_CACERT_BADFILE` (77),
/// `CURLE_SSL_SHUTDOWN_FAILED` (80), `CURLE_SSL_CRL_BADFILE` (82), `CURLE_SSL_ISSUER_ERROR` (83),
/// `CURLE_SSL_PINNEDPUBKEYNOTMATCH` (90), `CURLE_SSL_INVALIDCERTSTATUS` (91),
/// `CURLE_SSL_CLIENTCERT` (98) and `CURLE_ECH_REQUIRED` (101).
const TLS: [i32; 16] = [
    35, 53, 54, 58, 59, 60, 64, 66, 77, 80, 82, 83, 90, 91, 98, 101,
];

/// The wire's code for a transfer that ended with `code`, not [`OK`]. The half's own aborts end a
/// transfer with `CURLE_WRITE_ERROR` or `CURLE_ABORTED_BY_CALLBACK`; the engine answers those by
/// the reason it recorded, not by the code here.
pub(crate) fn code_of(code: i32) -> ErrorCode {
    if CONNECT.contains(&code) {
        ErrorCode::Connect
    } else if code == TIMED_OUT {
        ErrorCode::Timeout
    } else if TLS.contains(&code) {
        ErrorCode::Tls
    } else {
        ErrorCode::Io
    }
}
