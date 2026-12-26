//! WinHTTP called directly in its synchronous form, as a program with no framework calls it: one
//! session and one connection handle, with the options that matter for the comparison.

use std::ffi::c_void;

use windows::Win32::Networking::WinHttp;
use windows::core::{PCWSTR, w};

use super::requests::Place;
use super::{Answer, KEPT};

/// The most bytes one read asks for: the page on `WinHttpReadData` advises 8 KiB or more, and the
/// half reads 64 KiB.
const READ: u32 = 64 * 1024;

/// The longest wait for each step of a call, in ms: the name, the connection, a write, a read.
const STEP_LIMIT_MS: i32 = 10_000;

/// A handle, closed when it drops.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Handle {
        assert!(!raw.is_null(), "{}", windows::core::Error::from_thread());
        Handle(raw)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is live, and this is its last use.
        let _ = unsafe { WinHttp::WinHttpCloseHandle(self.0) };
    }
}

/// A session and its connection handle, dropped in the order of the fields.
pub struct Client {
    connection: Handle,
    session: Handle,
}

// SAFETY: a WinHTTP handle belongs to no thread, and `&mut self` keeps it to one at a time.
unsafe impl Send for Client {}

/// The library's name; Windows' own version says which one it is.
pub fn version() -> String {
    "WinHTTP of this Windows".to_owned()
}

impl Client {
    /// A session for the server at `place`. The server's certificate is among the system's roots.
    pub fn new(place: &Place) -> Client {
        // SAFETY: no agent and no named proxy.
        let session = Handle::new(unsafe {
            WinHttp::WinHttpOpen(
                PCWSTR::null(),
                WinHttp::WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        });
        // SAFETY: the session is live.
        unsafe {
            WinHttp::WinHttpSetTimeouts(
                session.0,
                STEP_LIMIT_MS,
                STEP_LIMIT_MS,
                STEP_LIMIT_MS,
                STEP_LIMIT_MS,
            )
        }
        .expect("the time limits are taken");
        // SAFETY: the session is live and the name NUL-terminated.
        let connection = Handle::new(unsafe {
            WinHttp::WinHttpConnect(session.0, w!("localhost"), place.port, 0)
        });
        let client = Client {
            connection,
            session,
        };
        let decoded =
            WinHttp::WINHTTP_DECOMPRESSION_FLAG_GZIP | WinHttp::WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
        set(
            &client.session,
            WinHttp::WINHTTP_OPTION_DECOMPRESSION,
            decoded,
        );
        let tls_12 = WinHttp::WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2;
        let versions = WinHttp::WINHTTP_OPTION_SECURE_PROTOCOLS;
        let newest = tls_12 | WinHttp::WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        // Windows 10 can refuse TLS 1.3, and the half asks for none there.
        if try_set(&client.session, versions, newest).is_err() {
            set(&client.session, versions, tls_12);
        }
        client
    }

    /// The answer to a `GET` of `path`, read as it comes.
    pub fn get(&mut self, _place: &Place, path: &str) -> Answer {
        let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
        // SAFETY: the connection is live, and the strings are NUL-terminated or null.
        let request = Handle::new(unsafe {
            WinHttp::WinHttpOpenRequest(
                self.connection.0,
                w!("GET"),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WinHttp::WINHTTP_FLAG_SECURE,
            )
        });
        set(
            &request,
            WinHttp::WINHTTP_OPTION_DISABLE_FEATURE,
            WinHttp::WINHTTP_DISABLE_REDIRECTS
                | WinHttp::WINHTTP_DISABLE_COOKIES
                | WinHttp::WINHTTP_DISABLE_AUTHENTICATION,
        );
        // SAFETY: the request is live and has no headers and no body of the caller's.
        unsafe {
            WinHttp::WinHttpSendRequest(request.0, None, None, 0, 0, 0).expect("it is sent");
            WinHttp::WinHttpReceiveResponse(request.0, std::ptr::null_mut()).expect("an answer");
        }
        let head = head(&request);
        let mut lines = head.split("\r\n");
        let status = lines.next().and_then(|line| line.split(' ').nth(1));
        let mut kept = vec![None; KEPT.len()];
        for (name, value) in lines.filter_map(|line| line.split_once(':')) {
            if let Some(at) = KEPT.iter().position(|kept| kept.eq_ignore_ascii_case(name)) {
                kept[at] = Some(value.trim().to_owned());
            }
        }
        let named = kept[0].as_ref().and_then(|text| text.parse().ok());
        Answer {
            status: status.and_then(|text| text.parse().ok()).expect("a status"),
            body: body(&request, named.unwrap_or(0)),
            kept,
        }
    }
}

fn set(handle: &Handle, option: u32, value: u32) {
    try_set(handle, option, value).expect("the option is taken");
}

fn try_set(handle: &Handle, option: u32, value: u32) -> windows::core::Result<()> {
    // SAFETY: the handle is live, and WinHTTP copies the bytes, a `DWORD` as each option here is.
    unsafe { WinHttp::WinHttpSetOption(Some(handle.0), option, Some(&value.to_ne_bytes())) }
}

/// The response's status line and headers.
fn head(request: &Handle) -> String {
    let mut text = vec![0_u16; 32 * 1024];
    let mut bytes = (text.len() * 2) as u32;
    // SAFETY: the request is live, and the buffer has the bytes it is said to have.
    unsafe {
        WinHttp::WinHttpQueryHeaders(
            request.0,
            WinHttp::WINHTTP_QUERY_RAW_HEADERS_CRLF,
            PCWSTR::null(),
            Some(text.as_mut_ptr().cast()),
            &raw mut bytes,
            std::ptr::null_mut(),
        )
    }
    .expect("the headers");
    String::from_utf16_lossy(&text[..bytes as usize / 2])
}

fn body(request: &Handle, named: usize) -> Vec<u8> {
    let mut body = Vec::with_capacity(named);
    let mut buffer = vec![0_u8; READ as usize];
    loop {
        let mut read = 0;
        // SAFETY: the request is live, and the buffer holds `READ` bytes.
        unsafe {
            WinHttp::WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), READ, &raw mut read)
        }
        .expect("a piece of the body");
        if read == 0 {
            return body;
        }
        body.extend_from_slice(&buffer[..read as usize]);
    }
}
