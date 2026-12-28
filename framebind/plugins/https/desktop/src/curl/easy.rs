//! One easy handle: a request's options, its header list and the three functions libcurl calls
//! while it runs.
//!
//! libcurl keeps the pointers it is given (the exchange, the body, the header list) until the
//! handle is reset, and even `curl_easy_cleanup` can call the header and progress functions. So
//! [`Easy::send`] resets the handle before it returns, also after a panic, and an idle handle holds
//! none of them.

use std::ffi::{CStr, c_char, c_int, c_long, c_uint, c_void};
use std::ptr::{self, NonNull};
use std::slice;

use framebind_plugin_https::platform::ErrorCode;
use zeroize::Zeroize;

use super::library::{Curl, CurlSlist, Library};
use crate::curl_rules::settings::{Callback, SecretText, Setting, option, send};
use crate::engine::{Exchange, Flow};

/// Stops the transfer when a write or header function returns it, as it is never a chunk's length.
/// Named `CURL_WRITEFUNC_ERROR` since 7.87.0. An older libcurl stops at any count that differs.
const REFUSED: usize = 0xFFFF_FFFF;

/// `CURL_BLOB_COPY` (`curl/easy.h`).
const BLOB_COPY: c_uint = 1;

/// `struct curl_blob` (`curl/easy.h`).
#[repr(C)]
struct CurlBlob {
    data: *const c_void,
    len: usize,
    flags: c_uint,
}

/// `curl_write_callback` (`curl/curl.h`), the header function's type too.
type DataFunction = unsafe extern "C" fn(*const c_char, usize, usize, *mut c_void) -> usize;
/// `curl_xferinfo_callback` (`curl/curl.h`). `curl_off_t` is 64 bits on every Linux target.
type ProgressFunction = unsafe extern "C" fn(*mut c_void, i64, i64, i64, i64) -> c_int;

/// One easy handle, used by one thread at a time and cleaned up when it drops.
pub(super) struct Easy {
    library: Library,
    handle: NonNull<Curl>,
}

// SAFETY: an easy handle may move between threads but not be used by two at once
// (`libcurl-thread(3)`). `Easy` is not `Sync`, every use of its handle but the drop takes `&mut
// self`, and between two sends the handle holds no pointer of the thread that used it.
unsafe impl Send for Easy {}

impl Easy {
    /// `None` when libcurl makes none.
    pub(super) fn new(library: Library) -> Option<Easy> {
        // SAFETY: the call takes no argument, and a `Library` in use was initialised
        // (`System::init`).
        let handle = NonNull::new(unsafe { (library.easy_init)() })?;
        let easy = Easy { library, handle };
        easy.leave_signals_alone();
        Some(easy)
    }

    /// Keeps libcurl from changing the process's `SIGPIPE` action, which it otherwise does when a
    /// handle is cleaned up.
    fn leave_signals_alone(&self) {
        // SAFETY: the handle is live, and the option takes a `long`. The result needs no check:
        // every request sets the option again, checked.
        let _ = unsafe {
            (self.library.easy_setopt)(self.handle.as_ptr(), option::NOSIGNAL, c_long::from(1))
        };
    }

    /// Sends the request of `table` with the headers `lines`, reads its response into `exchange`,
    /// and blocks until it ended.
    ///
    /// # Errors
    ///
    /// As [`send`]: nothing is sent when an option or a header line is refused.
    pub(super) fn send(
        &mut self,
        table: &[Setting<'_>],
        lines: &[SecretText],
        exchange: &mut Exchange<'_>,
    ) -> Result<(), ErrorCode> {
        let headers = HeaderList::new(self.library, lines).ok_or(ErrorCode::Io)?;
        let context: *mut c_void = ptr::from_mut(exchange).cast();
        // Declared after the list, so it drops first: the handle is reset before the list, the
        // exchange and the body go.
        let used = InUse(self);
        send(
            table,
            // SAFETY: `context` is the exchange, borrowed for this whole function and used by
            // nothing else in it. The exchange, the list and all that `table` borrows outlive
            // `used`.
            |setting| unsafe { used.0.set(setting, headers.first, context) },
            // SAFETY: the handle is live, and used by this thread alone (`&mut self`).
            || unsafe { (used.0.library.easy_perform)(used.0.handle.as_ptr()) },
        )
    }

    /// Sets one option and returns its `CURLcode`.
    ///
    /// # Safety
    ///
    /// `headers` is null or a live list, and `context` points to an `Exchange` that nothing else
    /// uses. Both, and what `setting` borrows, stay so until the handle is reset.
    pub(super) unsafe fn set(
        &self,
        setting: &Setting<'_>,
        headers: *mut CurlSlist,
        context: *mut c_void,
    ) -> c_int {
        let (set, handle) = (self.library.easy_setopt, self.handle.as_ptr());
        // SAFETY: the handle is live. The third argument has the type the option's documentation
        // names, which each `Setting` stands for: a `long`, a `curl_off_t` (64 bits), a pointer to
        // data or a function pointer of the option's prototype. Strings and the certificate are
        // copied. The list, the context and the body stay valid until the reset, by this function's
        // contract.
        unsafe {
            match *setting {
                Setting::Long(option, value) => set(handle, option, c_long::from(value)),
                Setting::Size(option, value) => set(handle, option, value),
                Setting::Text(option, text) => set(handle, option, text.as_ptr()),
                Setting::Body(option, body) => set(handle, option, body_pointer(body)),
                Setting::Clear(option) => set(handle, option, ptr::null::<c_char>()),
                Setting::Certificate(option, pem) => {
                    let blob = CurlBlob {
                        data: pem.as_ptr().cast(),
                        len: pem.len(),
                        flags: BLOB_COPY,
                    };
                    set(handle, option, ptr::from_ref(&blob))
                }
                Setting::Callback(option, Callback::Write) => {
                    set(handle, option, on_body as DataFunction)
                }
                Setting::Callback(option, Callback::Header) => {
                    set(handle, option, on_header as DataFunction)
                }
                Setting::Callback(option, Callback::Progress) => {
                    set(handle, option, on_progress as ProgressFunction)
                }
                Setting::Context(option) => set(handle, option, context),
                Setting::HeaderList(option) => set(handle, option, headers),
            }
        }
    }
}

impl Drop for Easy {
    fn drop(&mut self) {
        // SAFETY: the handle is live, this is its last use, and it holds no pointer of the half's,
        // as `InUse` reset it.
        unsafe { (self.library.easy_cleanup)(self.handle.as_ptr()) }
    }
}

/// A handle that holds pointers of one request. It is reset when this drops.
struct InUse<'a>(&'a mut Easy);

impl Drop for InUse<'_> {
    fn drop(&mut self) {
        // SAFETY: the handle is live and no transfer runs on it: `easy_perform` returned, or was
        // not called.
        unsafe { (self.0.library.easy_reset)(self.0.handle.as_ptr()) }
        self.0.leave_signals_alone();
    }
}

/// The pointer libcurl reads the body at. Never null, which would mean a read function.
fn body_pointer(body: &[u8]) -> *const c_char {
    if body.is_empty() {
        return c"".as_ptr();
    }
    body.as_ptr().cast()
}

/// A `curl_slist` of header lines, each a copy libcurl made. It is wiped and freed when it drops.
struct HeaderList {
    library: Library,
    first: *mut CurlSlist,
}

impl HeaderList {
    /// `None` when libcurl has no memory for one.
    fn new(library: Library, lines: &[SecretText]) -> Option<HeaderList> {
        let mut list = HeaderList {
            library,
            first: ptr::null_mut(),
        };
        for line in lines {
            // SAFETY: `first` is null or the live list, and the line is NUL-terminated and copied.
            // On failure the result is null and the list so far stays this value's.
            let first = unsafe { (library.slist_append)(list.first, line.as_c_str().as_ptr()) };
            if first.is_null() {
                return None;
            }
            list.first = first;
        }
        Some(list)
    }

    /// Overwrites every line with zeros. libcurl can still free the list.
    fn wipe(&mut self) {
        let mut node = self.first;
        while !node.is_null() {
            // SAFETY: `node` is one of the live list's, whose `data` is a NUL-terminated string
            // that `curl_slist_append` allocated for this list alone. No transfer uses the list.
            unsafe {
                if !(*node).data.is_null() {
                    let len = CStr::from_ptr((*node).data).count_bytes();
                    slice::from_raw_parts_mut((*node).data, len).zeroize();
                }
                node = (*node).next;
            }
        }
    }
}

impl Drop for HeaderList {
    fn drop(&mut self) {
        self.wipe();
        // SAFETY: `first` is null, which the function takes, or the live list, last used here.
        unsafe { (self.library.slist_free_all)(self.first) }
    }
}

/// The `size * count` bytes of a data function's arguments.
///
/// # Safety
///
/// `data` points to that many bytes, live for `'a`, when there are any.
unsafe fn chunk<'a>(data: *const c_char, size: usize, count: usize) -> Option<&'a [u8]> {
    let len = size.checked_mul(count)?;
    if len == 0 {
        return Some(&[]);
    }
    if data.is_null() {
        return None;
    }
    // SAFETY: `data` is not null and points to `len` live bytes, by this function's contract.
    Some(unsafe { slice::from_raw_parts(data.cast(), len) })
}

/// Passes the bytes of a data function to `take`. Returns the count to answer libcurl.
///
/// # Safety
///
/// As [`chunk`], and `context` is the pointer of [`Easy::set`], with no other use of the exchange
/// during the call.
unsafe fn deliver(
    data: *const c_char,
    size: usize,
    count: usize,
    context: *mut c_void,
    take: fn(&mut Exchange<'_>, &[u8]) -> Flow,
) -> usize {
    // SAFETY: both by this function's contract. libcurl calls one function of a handle at a time,
    // on the thread in `easy_perform`, so this is the only reference to the exchange.
    let (bytes, exchange) = unsafe {
        (
            chunk(data, size, count),
            context.cast::<Exchange<'_>>().as_mut(),
        )
    };
    let (Some(bytes), Some(exchange)) = (bytes, exchange) else {
        return REFUSED;
    };
    match take(exchange, bytes) {
        Flow::Continue => bytes.len(),
        Flow::Abort => REFUSED,
    }
}

/// `CURLOPT_WRITEFUNCTION`: a chunk of the body. It cannot unwind, as `Exchange::body` catches a
/// panic.
///
/// # Safety
///
/// Called by libcurl during `easy_perform`, with the context of [`Easy::set`].
unsafe extern "C" fn on_body(
    data: *const c_char,
    size: usize,
    count: usize,
    context: *mut c_void,
) -> usize {
    // SAFETY: libcurl gives `size * count` bytes live for the call, and the context.
    unsafe {
        deliver(data, size, count, context, |exchange, bytes| {
            exchange.body(bytes)
        })
    }
}

/// `CURLOPT_HEADERFUNCTION`: one whole header line. It cannot unwind, as `Exchange::header` catches
/// a panic.
///
/// # Safety
///
/// As [`on_body`].
unsafe extern "C" fn on_header(
    data: *const c_char,
    size: usize,
    count: usize,
    context: *mut c_void,
) -> usize {
    // SAFETY: as in `on_body`.
    unsafe {
        deliver(data, size, count, context, |exchange, line| {
            exchange.header(line)
        })
    }
}

/// `CURLOPT_XFERINFOFUNCTION`: any result but 0 stops the transfer. libcurl calls it about once a
/// second while nothing moves. It only reads a flag, which cannot panic.
///
/// # Safety
///
/// As [`on_body`].
unsafe extern "C" fn on_progress(
    context: *mut c_void,
    _to_download: i64,
    _downloaded: i64,
    _to_upload: i64,
    _uploaded: i64,
) -> c_int {
    // SAFETY: `context` is the pointer of `Easy::set`, and nothing else uses the exchange now.
    let exchange = unsafe { context.cast::<Exchange<'_>>().as_ref() };
    c_int::from(exchange.is_none_or(Exchange::should_stop))
}
