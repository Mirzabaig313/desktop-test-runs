//! What a WinHTTP error means on the wire. The numbers are Microsoft's "Error Messages
//! (Winhttp.h)" page's; `winhttp` checks them against the bindings when it compiles.

use framebind_plugin_https::platform::ErrorCode;

/// `ERROR_WINHTTP_TIMEOUT`.
pub(crate) const TIMEOUT: u32 = 12_002;
/// `ERROR_WINHTTP_INCORRECT_HANDLE_STATE`.
pub(crate) const INCORRECT_STATE: u32 = 12_019;
/// `ERROR_WINHTTP_INTERNAL_ERROR`, for a fault the half finds itself in what WinHTTP gives.
pub(crate) const INTERNAL: u32 = 12_004;

/// The errors of a kept connection that its server closed as a request went out on it, with no
/// answer: `ERROR_WINHTTP_CONNECTION_ERROR` (12030), `ERROR_WINHTTP_INVALID_SERVER_RESPONSE`
/// (12152) and `ERROR_WINHTTP_OPERATION_CANCELLED` (12017), each measured on Windows Server 2022
/// and 2025 for a connection that is reset or closed as the request goes out.
pub(crate) const UNANSWERED: [u32; 3] = [12_030, 12_152, 12_017];

/// No server or proxy was reached: `ERROR_WINHTTP_NAME_NOT_RESOLVED` (12007),
/// `ERROR_WINHTTP_CANNOT_CONNECT` (12029), and the errors of the search for a proxy:
/// `ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT` (12166), `ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT`
/// (12167), `ERROR_WINHTTP_UNHANDLED_SCRIPT_TYPE` (12176), `ERROR_WINHTTP_SCRIPT_EXECUTION_ERROR`
/// (12177), `ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR` (12178) and
/// `ERROR_WINHTTP_AUTODETECTION_FAILED` (12180).
pub(crate) const CONNECT: [u32; 8] = [
    12_007, 12_029, 12_166, 12_167, 12_176, 12_177, 12_178, 12_180,
];

/// A secure connection failed: `ERROR_WINHTTP_SECURE_CERT_DATE_INVALID` (12037),
/// `ERROR_WINHTTP_SECURE_CERT_CN_INVALID` (12038), `ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED`
/// (12044), `ERROR_WINHTTP_SECURE_INVALID_CA` (12045), `ERROR_WINHTTP_SECURE_CERT_REV_FAILED`
/// (12057), `ERROR_WINHTTP_SECURE_CHANNEL_ERROR` (12157), `ERROR_WINHTTP_SECURE_INVALID_CERT`
/// (12169), `ERROR_WINHTTP_SECURE_CERT_REVOKED` (12170), `ERROR_WINHTTP_SECURE_FAILURE` (12175),
/// `ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE` (12179), `ERROR_WINHTTP_CLIENT_CERT_NO_PRIVATE_KEY`
/// (12185), `ERROR_WINHTTP_CLIENT_CERT_NO_ACCESS_PRIVATE_KEY` (12186),
/// `ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED_PROXY` (12187) and
/// `ERROR_WINHTTP_SECURE_FAILURE_PROXY` (12188).
pub(crate) const TLS: [u32; 14] = [
    12_037, 12_038, 12_044, 12_045, 12_057, 12_157, 12_169, 12_170, 12_175, 12_179, 12_185, 12_186,
    12_187, 12_188,
];

/// The wire's code for the Win32 error `error`. `ERROR_WINHTTP_RESEND_REQUEST` (12032) asks for
/// the request to be sent again, which the half never does: it reads as [`ErrorCode::Io`], as
/// every error not named here does.
pub(crate) fn code_of(error: u32) -> ErrorCode {
    if CONNECT.contains(&error) {
        ErrorCode::Connect
    } else if error == TIMEOUT {
        ErrorCode::Timeout
    } else if TLS.contains(&error) {
        ErrorCode::Tls
    } else {
        ErrorCode::Io
    }
}
