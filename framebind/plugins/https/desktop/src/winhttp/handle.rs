//! An owned `HINTERNET`: closed once, when it drops; and the check that the numbers `winhttp_rules`
//! writes by hand, so that every host tests them, are the bindings'.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::slice;

use windows::Win32::Networking::WinHttp;
use windows::core::Error;

use crate::winhttp_rules::codes;
use crate::winhttp_rules::progress::status;
use crate::winhttp_rules::settings::{self, Setting, Value, option};

/// A session, connection or request handle. A child is closed before its parent: each owner drops
/// them in that order.
pub(super) struct Handle(NonNull<c_void>);

// SAFETY: a WinHTTP handle belongs to no thread: any thread may call WinHTTP with it ("a call
// might start from one thread, but any other thread can receive the callback", the
// `WINHTTP_STATUS_CALLBACK` page). It closes when its one owner drops, so no other call uses it
// then; a request can close in one of its reports in place of that (`request`).
unsafe impl Send for Handle {}
// SAFETY: as above. A session is the one handle that threads share, and only to make connections
// from it, at the same time too. No page says so in words; it is the practice of other clients:
// .NET's `WinHttpHandler` calls `WinHttpConnect` on one session from every thread that sends.
unsafe impl Sync for Handle {}

impl Handle {
    /// Takes `raw`, which a WinHTTP function just made; `None` for null, its failure.
    pub(super) fn new(raw: *mut c_void) -> Option<Handle> {
        NonNull::new(raw).map(Handle)
    }

    pub(super) fn as_ptr(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    /// Sets one option; its Win32 error.
    pub(super) fn set(&self, setting: &Setting) -> Result<(), u32> {
        let bytes = match &setting.value {
            Value::Nothing => return self.set_bytes(setting.option, None),
            Value::One(words) => bytes_of(words),
            Value::Two(words) => bytes_of(words),
            Value::Mark(words) => bytes_of(words),
        };
        self.set_bytes(setting.option, Some(bytes))
    }

    /// Sets the value the handle's reports carry; its Win32 error.
    pub(super) fn set_context(&self, context: usize) -> Result<(), u32> {
        self.set_words(WinHttp::WINHTTP_OPTION_CONTEXT_VALUE, &[context])
    }

    /// Sets `option` to `words`; its Win32 error.
    pub(super) fn set_words<T: Word>(&self, option: u32, words: &[T]) -> Result<(), u32> {
        self.set_bytes(option, Some(bytes_of(words)))
    }

    /// Sets `option` to `bytes`, which WinHTTP copies.
    fn set_bytes(&self, option: u32, bytes: Option<&[u8]>) -> Result<(), u32> {
        // SAFETY: the handle is live (this value owns it), and the bytes are live for the call and
        // have the length the binding passes.
        let set = unsafe { WinHttp::WinHttpSetOption(Some(self.as_ptr()), option, bytes) };
        set.map_err(|error| win32_error(&error))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is live, this is its last use, and no call of WinHTTP runs on it: each
        // call borrows this value. A failure leaves nothing to do.
        let _ = unsafe { WinHttp::WinHttpCloseHandle(self.as_ptr()) };
    }
}

/// An integer type, every byte of which is one: no padding.
pub(super) trait Word: Copy {}
impl Word for u32 {}
impl Word for u64 {}
impl Word for usize {}

/// The bytes of `words`, which stay aligned as WinHTTP reads them.
fn bytes_of<T: Word>(words: &[T]) -> &[u8] {
    // SAFETY: the words are initialised and live as long as the result, have no padding (`Word`),
    // and the length is theirs.
    unsafe { slice::from_raw_parts(words.as_ptr().cast(), size_of_val(words)) }
}

/// `RTL_OSVERSIONINFOW` of `winnt.h`. Declared here because the bindings' own needs the `windows`
/// feature `Win32_System_SystemInformation`.
#[repr(C)]
struct VersionInfo {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    service_pack: [u16; 128],
}

windows::core::link!("ntdll.dll" "system" fn RtlGetVersion(version: *mut VersionInfo) -> i32);

/// The number of this Windows' build, whatever version the program's manifest names; 0 when Windows
/// does not say, which reads as an old one.
pub(super) fn windows_build() -> u32 {
    let mut version = VersionInfo {
        size: u32::try_from(size_of::<VersionInfo>()).unwrap_or(0),
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    // SAFETY: the pointer is to a writable value of the function's own type, whose first field is
    // its size, as the page asks.
    let status = unsafe { RtlGetVersion(&raw mut version) };
    if status == 0 { version.build } else { 0 }
}

/// The Win32 error in `error`: the low 16 bits of the `HRESULT` that wraps it.
pub(super) fn win32_error(error: &Error) -> u32 {
    error.code().0.cast_unsigned() & 0xFFFF
}

const fn same<const N: usize>(ours: [u32; N], theirs: [u32; N]) -> bool {
    let mut at = 0;
    while at < N {
        if ours[at] != theirs[at] {
            return false;
        }
        at += 1;
    }
    true
}

const _: () = assert!(same(
    [
        option::RECEIVE_RESPONSE_TIMEOUT,
        option::CLIENT_CERT_CONTEXT,
        option::DISABLE_FEATURE,
        option::AUTOLOGON_POLICY,
        option::SECURE_PROTOCOLS,
        option::REDIRECT_POLICY,
        option::MAX_RESPONSE_HEADER_SIZE,
        option::DECOMPRESSION,
        option::ENABLE_HTTP_PROTOCOL,
        option::IPV6_FAST_FALLBACK,
        option::DISABLE_SECURE_PROTOCOL_FALLBACK,
        option::TLS_PROTOCOL_INSECURE_FALLBACK,
        option::FAILED_CONNECTION_RETRIES,
        option::MATCH_CONNECTION_GUID,
        option::DISABLE_GLOBAL_POOLING,
    ],
    [
        WinHttp::WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT,
        WinHttp::WINHTTP_OPTION_CLIENT_CERT_CONTEXT,
        WinHttp::WINHTTP_OPTION_DISABLE_FEATURE,
        WinHttp::WINHTTP_OPTION_AUTOLOGON_POLICY,
        WinHttp::WINHTTP_OPTION_SECURE_PROTOCOLS,
        WinHttp::WINHTTP_OPTION_REDIRECT_POLICY,
        WinHttp::WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE,
        WinHttp::WINHTTP_OPTION_DECOMPRESSION,
        WinHttp::WINHTTP_OPTION_ENABLE_HTTP_PROTOCOL,
        WinHttp::WINHTTP_OPTION_IPV6_FAST_FALLBACK,
        WinHttp::WINHTTP_OPTION_DISABLE_SECURE_PROTOCOL_FALLBACK,
        WinHttp::WINHTTP_OPTION_TLS_PROTOCOL_INSECURE_FALLBACK,
        WinHttp::WINHTTP_OPTION_FAILED_CONNECTION_RETRIES,
        WinHttp::WINHTTP_OPTION_MATCH_CONNECTION_GUID,
        WinHttp::WINHTTP_OPTION_DISABLE_GLOBAL_POOLING,
    ],
));

// The mark: the GUID's 16 bytes, then the flags.
const _: () = assert!(
    size_of::<WinHttp::WINHTTP_MATCH_CONNECTION_GUID>() == size_of::<[u64; 3]>()
        && std::mem::offset_of!(WinHttp::WINHTTP_MATCH_CONNECTION_GUID, ullFlags) == 16
        && settings::REQUIRE_MARK
            == WinHttp::WINHTTP_MATCH_CONNECTION_GUID_FLAG_REQUIRE_MARKED_CONNECTION as u64
);

const _: () = assert!(same(
    [
        settings::TLS_1_2,
        settings::NO_COOKIES,
        settings::NO_REDIRECTS,
        settings::NO_AUTHENTICATION,
        settings::NO_KEEP_ALIVE,
        settings::REDIRECT_NEVER,
        settings::AUTOLOGON_HIGH,
        settings::GZIP_AND_DEFLATE,
    ],
    [
        WinHttp::WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
        WinHttp::WINHTTP_DISABLE_COOKIES,
        WinHttp::WINHTTP_DISABLE_REDIRECTS,
        WinHttp::WINHTTP_DISABLE_AUTHENTICATION,
        WinHttp::WINHTTP_DISABLE_KEEP_ALIVE,
        WinHttp::WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
        WinHttp::WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        WinHttp::WINHTTP_DECOMPRESSION_FLAG_GZIP | WinHttp::WINHTTP_DECOMPRESSION_FLAG_DEFLATE,
    ],
));

const _: () = assert!(same(
    [
        status::CONNECTING_TO_SERVER,
        status::CONNECTED_TO_SERVER,
        status::SENDING_REQUEST,
        status::HEADERS_AVAILABLE,
        status::READ_COMPLETE,
        status::WRITE_COMPLETE,
        status::REQUEST_ERROR,
        status::SENDREQUEST_COMPLETE,
    ],
    [
        WinHttp::WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER,
        WinHttp::WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER,
        WinHttp::WINHTTP_CALLBACK_STATUS_SENDING_REQUEST,
        WinHttp::WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE,
        WinHttp::WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
        WinHttp::WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE,
        WinHttp::WINHTTP_CALLBACK_STATUS_REQUEST_ERROR,
        WinHttp::WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE,
    ],
));

const _: () = assert!(same(
    [
        codes::TIMEOUT,
        codes::INCORRECT_STATE,
        codes::INTERNAL,
        codes::UNANSWERED[0],
        codes::UNANSWERED[1],
        codes::UNANSWERED[2],
    ],
    [
        WinHttp::ERROR_WINHTTP_TIMEOUT,
        WinHttp::ERROR_WINHTTP_INCORRECT_HANDLE_STATE,
        WinHttp::ERROR_WINHTTP_INTERNAL_ERROR,
        WinHttp::ERROR_WINHTTP_CONNECTION_ERROR,
        WinHttp::ERROR_WINHTTP_INVALID_SERVER_RESPONSE,
        WinHttp::ERROR_WINHTTP_OPERATION_CANCELLED,
    ],
));

const _: () = assert!(same(
    codes::CONNECT,
    [
        WinHttp::ERROR_WINHTTP_NAME_NOT_RESOLVED,
        WinHttp::ERROR_WINHTTP_CANNOT_CONNECT,
        WinHttp::ERROR_WINHTTP_BAD_AUTO_PROXY_SCRIPT,
        WinHttp::ERROR_WINHTTP_UNABLE_TO_DOWNLOAD_SCRIPT,
        WinHttp::ERROR_WINHTTP_UNHANDLED_SCRIPT_TYPE,
        WinHttp::ERROR_WINHTTP_SCRIPT_EXECUTION_ERROR,
        WinHttp::ERROR_WINHTTP_AUTO_PROXY_SERVICE_ERROR,
        WinHttp::ERROR_WINHTTP_AUTODETECTION_FAILED,
    ],
));

const _: () = assert!(same(
    codes::TLS,
    [
        WinHttp::ERROR_WINHTTP_SECURE_CERT_DATE_INVALID,
        WinHttp::ERROR_WINHTTP_SECURE_CERT_CN_INVALID,
        WinHttp::ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED,
        WinHttp::ERROR_WINHTTP_SECURE_INVALID_CA,
        WinHttp::ERROR_WINHTTP_SECURE_CERT_REV_FAILED,
        WinHttp::ERROR_WINHTTP_SECURE_CHANNEL_ERROR,
        WinHttp::ERROR_WINHTTP_SECURE_INVALID_CERT,
        WinHttp::ERROR_WINHTTP_SECURE_CERT_REVOKED,
        WinHttp::ERROR_WINHTTP_SECURE_FAILURE,
        WinHttp::ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE,
        WinHttp::ERROR_WINHTTP_CLIENT_CERT_NO_PRIVATE_KEY,
        WinHttp::ERROR_WINHTTP_CLIENT_CERT_NO_ACCESS_PRIVATE_KEY,
        WinHttp::ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED_PROXY,
        WinHttp::ERROR_WINHTTP_SECURE_FAILURE_PROXY,
    ],
));
