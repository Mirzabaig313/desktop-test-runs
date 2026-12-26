//! One request handle, what WinHTTP holds of the half while it lives, and the function WinHTTP
//! reports to.
//!
//! WinHTTP keeps one pointer: the request's [`Context`], which holds the progress and the one
//! buffer it reads and writes. The handle owns a count of the context, taken back at
//! `WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING`, the last report of a handle, which comes once the
//! handle is being closed, on a thread of WinHTTP's or on ours. So a request that is given up in
//! the middle returns at once, and what WinHTTP still uses lives until it stops. The caller's body,
//! headers and reply are never lent to it.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;
use std::sync::Arc;

use framebind_plugin_https::platform::{ErrorCode, TaskSpec};
use framebind_text::unwind::drop_panic_payload;
use windows::Win32::Networking::WinHttp;
use windows::core::PCWSTR;
use zeroize::Zeroizing;

use super::handle::{Handle, Word, win32_error};
use crate::engine::MAX_RESPONSE_HEADER_BYTES;
use crate::winhttp_rules::closing::Closing;
use crate::winhttp_rules::codes::{INCORRECT_STATE, INTERNAL};
use crate::winhttp_rules::progress::{Operation, Progress, Report};
use crate::winhttp_rules::settings::{new_connection, request_settings, set_all, timeouts};
use crate::winhttp_rules::steps::{BUFFER_BYTES, Origin, RequestCalls};
use crate::winhttp_rules::text::{Target, WideText, header_text, is_the_checked_url, target, verb};

/// The reports the callback gets: the end of each operation, the start of a connection and of a
/// sending, and the end of the handle.
const REPORTS: u32 = WinHttp::WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
    | WinHttp::WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE
    | WinHttp::WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
    | WinHttp::WINHTTP_CALLBACK_STATUS_READ_COMPLETE
    | WinHttp::WINHTTP_CALLBACK_STATUS_REQUEST_ERROR
    // `WINHTTP_CALLBACK_FLAG_SEND_REQUEST`, which the bindings leave out.
    | WinHttp::WINHTTP_CALLBACK_STATUS_SENDING_REQUEST
    | WinHttp::WINHTTP_CALLBACK_STATUS_REQUEST_SENT
    // `WINHTTP_CALLBACK_FLAG_CONNECT_TO_SERVER`, which the bindings leave out.
    | WinHttp::WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER
    | WinHttp::WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER
    // `WINHTTP_CALLBACK_FLAG_HANDLES`, which the bindings leave out.
    | WinHttp::WINHTTP_CALLBACK_STATUS_HANDLE_CREATED
    | WinHttp::WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING;

/// The path goes out as it is given: nothing in it or in its query is escaped.
const OPEN_FLAGS: WinHttp::WINHTTP_OPEN_REQUEST_FLAGS = WinHttp::WINHTTP_OPEN_REQUEST_FLAGS(
    WinHttp::WINHTTP_FLAG_SECURE.0
        | WinHttp::WINHTTP_FLAG_ESCAPE_DISABLE.0
        | WinHttp::WINHTTP_FLAG_ESCAPE_DISABLE_QUERY.0,
);

/// More UTF-16 units than the longest head WinHTTP takes has (`MAX_RESPONSE_HEADER_SIZE`): a
/// longer one is refused before memory is taken for it.
const MAX_HEAD_UNITS: usize = 2 * MAX_RESPONSE_HEADER_BYTES;

/// What WinHTTP uses of one request.
pub(super) struct Context {
    progress: Arc<Progress>,
    /// Who closes the request's handle: its [`Request`], or the callback for a write that must not
    /// go on.
    closing: Closing,
    /// [`BUFFER_BYTES`] long, wiped when it drops: a piece of the request's body on its way out,
    /// or of the response's on its way in. While an operation runs only WinHTTP uses it; while
    /// none does, only the pool thread.
    buffer: UnsafeCell<Zeroizing<Vec<u8>>>,
}

// SAFETY: the progress is `Sync`. The buffer is reached by the pool thread through `Request`,
// which looks first that no operation runs, and by WinHTTP while one does; the callback never
// touches it. The progress's lock orders the two.
unsafe impl Sync for Context {}

/// One request, used by the pool thread that made it. Its drop closes it, whatever it does then.
pub(super) struct Request {
    /// Closed by the drop below, before the connection, unless the callback closed it. After such a
    /// close no operation starts on it (`Progress::start` refuses), and the wait for the one that
    /// ran ends with an error, at which the steps end.
    handle: ManuallyDrop<Handle>,
    _connection: Handle,
    context: Arc<Context>,
}

impl Drop for Request {
    fn drop(&mut self) {
        if self.context.closing.begin() {
            // SAFETY: the one drop of the handle, in the drop of its owner, which uses it no more.
            unsafe { ManuallyDrop::drop(&mut self.handle) };
        } else {
            self.context.closing.wait();
        }
    }
}

impl Request {
    /// The request of `task` in `session`, ready to send. `keeps_connection` and `mark` are as
    /// `request_settings` takes them.
    ///
    /// # Errors
    ///
    /// [`ErrorCode::Refused`] for a task no check passes, and [`ErrorCode::Io`] when WinHTTP
    /// refuses a handle, an option or a header, or made another URL of the path. Nothing is sent.
    pub(super) fn open(
        session: &Handle,
        task: &TaskSpec,
        keeps_connection: bool,
        mark: Option<u64>,
    ) -> Result<Request, ErrorCode> {
        let target = target(task)?;
        let headers = header_text(task)?;
        let (connection, handle) =
            open_handles(session, &target, &verb(task.method)).ok_or(ErrorCode::Io)?;
        let context = Arc::new(Context {
            progress: Arc::new(Progress::default()),
            closing: Closing::default(),
            buffer: UnsafeCell::new(Zeroizing::new(vec![0; BUFFER_BYTES])),
        });
        attach(&handle, &context)?;
        let request = Request {
            handle: ManuallyDrop::new(handle),
            _connection: connection,
            context,
        };
        let table = request_settings(task, keeps_connection, mark);
        set_all(&table, |setting| request.handle.set(setting))?;
        request.finish(task, &headers)?;
        Ok(request)
    }

    /// The progress WinHTTP's reports go to.
    pub(super) fn progress(&self) -> Arc<Progress> {
        Arc::clone(&self.context.progress)
    }

    /// The context, which this does not keep alive.
    #[cfg(test)]
    pub(super) fn context_for_test(&self) -> std::sync::Weak<Context> {
        Arc::downgrade(&self.context)
    }

    /// Sets the timeouts and the headers, then looks that the URL is still the checked one.
    fn finish(&self, task: &TaskSpec, headers: &WideText) -> Result<(), ErrorCode> {
        let [resolve, connect, send, receive] = timeouts(task);
        // Refused, the request goes on: the half keeps the bounds itself.
        // SAFETY: the handle is live.
        let _ = unsafe {
            WinHttp::WinHttpSetTimeouts(self.handle.as_ptr(), resolve, connect, send, receive)
        };
        if !headers.is_empty() {
            // SAFETY: the handle is live, and the text is live for the call, which copies it, with
            // the length the binding passes.
            let added = unsafe {
                WinHttp::WinHttpAddRequestHeaders(
                    self.handle.as_ptr(),
                    headers,
                    WinHttp::WINHTTP_ADDREQ_FLAG_ADD,
                )
            };
            added.map_err(|_| ErrorCode::Io)?;
        }
        if self.is_for_the_checked_url(task) {
            Ok(())
        } else {
            Err(ErrorCode::Io)
        }
    }

    /// Whether WinHTTP's URL of the request is the checked one.
    fn is_for_the_checked_url(&self, task: &TaskSpec) -> bool {
        // Room for a named port 443 and the NUL. A longer URL is another one.
        let mut url = Zeroizing::new(vec![0u16; task.url.len() + ":443".len() + 1]);
        let mut bytes = u32::try_from(size_of_val(url.as_slice())).unwrap_or(0);
        // SAFETY: the handle is live, and the buffer is writable for `bytes` bytes, its length.
        let read = unsafe {
            WinHttp::WinHttpQueryOption(
                self.handle.as_ptr(),
                WinHttp::WINHTTP_OPTION_URL,
                Some(url.as_mut_ptr().cast()),
                &raw mut bytes,
            )
        };
        // The unread rest of the buffer is NULs, which the check leaves out.
        read.is_ok() && is_the_checked_url(task, &url)
    }

    /// The buffer's pointer, for an operation that starts now.
    ///
    /// # Safety
    ///
    /// Called inside [`Progress::start`], whose operation is the one user of the buffer until its
    /// report comes.
    unsafe fn buffer_mut(&self) -> *mut u8 {
        // SAFETY: the caller's duty: no other operation runs, and the pool thread, which is this
        // one, holds no reference into the buffer: `piece` lends one only as long as it lends
        // `self`, and every method that starts an operation takes `&mut self`.
        unsafe { (*self.context.buffer.get()).as_mut_ptr() }
    }
}

/// The connection to `target` in `session` and a request on it, both unsent; `None` when WinHTTP
/// refuses one.
pub(super) fn open_handles(
    session: &Handle,
    target: &Target,
    verb: &WideText,
) -> Option<(Handle, Handle)> {
    // SAFETY: the session is live and the host NUL-terminated; both outlive the call, which copies
    // the host. The last argument is reserved and 0.
    let connection = unsafe {
        WinHttp::WinHttpConnect(
            session.as_ptr(),
            PCWSTR(target.host.as_ptr()),
            target.port,
            0,
        )
    };
    let connection = Handle::new(connection)?;
    // SAFETY: the connection is live, the texts are NUL-terminated and copied by the call, and null
    // is a documented value of the version (HTTP/1.1), the referrer and the accepted types (none).
    let request = unsafe {
        WinHttp::WinHttpOpenRequest(
            connection.as_ptr(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(target.path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            OPEN_FLAGS,
        )
    };
    Some((connection, Handle::new(request)?))
}

/// Whether WinHTTP takes a mark on a request of `session`, tried on one that is never sent.
pub(super) fn knows_marks(session: &Handle) -> bool {
    let handles = open_handles(session, &Target::unsent(), &verb(c"GET"));
    handles.is_some_and(|(_connection, request)| request.set(&new_connection(0)).is_ok())
}

/// Hands `handle` a count of `context` and the function that reports to it. From then on the
/// handle's close ends in `HANDLE_CLOSING`, which gives the count back.
fn attach(handle: &Handle, context: &Arc<Context>) -> Result<(), ErrorCode> {
    let held = Arc::into_raw(Arc::clone(context));
    // The context goes first: a report with none would be lost.
    let is_set = handle.set_context(held.expose_provenance()).is_ok();
    let has_function = is_set && {
        // SAFETY: the handle is live, the function has the callback's type and lives as long as
        // the program, and the last argument is reserved and 0.
        let before = unsafe {
            WinHttp::WinHttpSetStatusCallback(handle.as_ptr(), Some(on_status), REPORTS, 0)
        };
        // `WINHTTP_INVALID_STATUS_CALLBACK`, which is -1 as a pointer.
        before.is_none_or(|before| before as usize != usize::MAX)
    };
    if has_function {
        return Ok(());
    }
    // SAFETY: `held` came from `into_raw` just now, and WinHTTP has no function to hand it to, so
    // nothing else takes this count back.
    drop(unsafe { Arc::from_raw(held) });
    Err(ErrorCode::Io)
}

impl RequestCalls for Request {
    fn send(&mut self, body_len: u32) -> Result<(), u32> {
        let context = Arc::as_ptr(&self.context).expose_provenance();
        self.context.progress.start(Operation::Send, || {
            // SAFETY: the handle is live. No header text and no body are passed, so WinHTTP keeps
            // no pointer but the context, whose count the handle holds (`attach`).
            let sent = unsafe {
                WinHttp::WinHttpSendRequest(self.handle.as_ptr(), None, None, 0, body_len, context)
            };
            sent.map_err(|error| win32_error(&error))
        })
    }

    fn write(&mut self, piece: &[u8]) -> Result<(), u32> {
        let len = u32::try_from(piece.len()).map_err(|_| INTERNAL)?;
        if piece.len() > BUFFER_BYTES {
            return Err(INTERNAL);
        }
        self.context.progress.start(Operation::Write, || {
            // SAFETY: inside `start`, as `buffer_mut` asks. The buffer holds `BUFFER_BYTES`, at
            // least the piece's length, checked above, and is no part of `piece`: `&mut self` ends
            // every loan of `piece()`. The handle is live, and the context, with the buffer, lives
            // until its last report.
            let written = unsafe {
                let buffer = self.buffer_mut();
                ptr::copy_nonoverlapping(piece.as_ptr(), buffer, piece.len());
                WinHttp::WinHttpWriteData(
                    self.handle.as_ptr(),
                    Some(buffer.cast_const().cast()),
                    len,
                    ptr::null_mut(),
                )
            };
            written.map_err(|error| win32_error(&error))
        })
    }

    fn receive(&mut self) -> Result<(), u32> {
        self.context.progress.start(Operation::Receive, || {
            // SAFETY: the handle is live, and the second argument is reserved and null.
            let started =
                unsafe { WinHttp::WinHttpReceiveResponse(self.handle.as_ptr(), ptr::null_mut()) };
            started.map_err(|error| win32_error(&error))
        })
    }

    fn read(&mut self) -> Result<(), u32> {
        let len = u32::try_from(BUFFER_BYTES).map_err(|_| INTERNAL)?;
        self.context.progress.start(Operation::Read, || {
            // SAFETY: inside `start`, as `buffer_mut` asks. The buffer is writable for
            // `BUFFER_BYTES` and lives, with the context, until the handle's last report. The
            // count's pointer is null, as the page asks in this mode. The handle is live.
            let started = unsafe {
                let buffer = self.buffer_mut();
                WinHttp::WinHttpReadData(self.handle.as_ptr(), buffer.cast(), len, ptr::null_mut())
            };
            started.map_err(|error| win32_error(&error))
        })
    }

    fn origin(&mut self) -> Result<Origin, u32> {
        if !self.context.progress.is_idle() {
            return Err(INCORRECT_STATE);
        }
        Ok(Origin {
            is_a_proxys: self.is_a_proxys_answer()?,
            has_certificate: self.has_certificate(),
        })
    }

    fn head(&mut self) -> Result<WideText, u32> {
        if !self.context.progress.is_idle() {
            return Err(INCORRECT_STATE);
        }
        let mut bytes = 0;
        // It fails for want of a buffer, and writes the length it needs, its NUL included.
        let asked = self.query_head(None, &mut bytes);
        let units = usize::try_from(bytes).unwrap_or(usize::MAX) / size_of::<u16>();
        if units == 0 {
            return Err(asked.err().unwrap_or(INTERNAL));
        }
        if units > MAX_HEAD_UNITS {
            return Err(INTERNAL);
        }
        let mut text = Zeroizing::new(vec![0u16; units]);
        self.query_head(Some(&mut text), &mut bytes)?;
        // On success, the length without the NUL.
        text.truncate(usize::try_from(bytes).unwrap_or(0) / size_of::<u16>());
        Ok(text)
    }

    fn piece(&self, len: usize) -> Option<&[u8]> {
        if len > BUFFER_BYTES || !self.context.progress.is_idle() {
            return None;
        }
        // SAFETY: no operation runs, so WinHTTP does not use the buffer, and none starts while this
        // loan of `self` lasts: every method that starts one takes `&mut self`. The buffer is
        // initialised and at least `len` long.
        Some(unsafe { slice::from_raw_parts((*self.context.buffer.get()).as_ptr(), len) })
    }
}

impl Request {
    /// `WINHTTP_OPTION_IS_PROXY_CONNECT_RESPONSE`, a `BOOL`.
    fn is_a_proxys_answer(&self) -> Result<bool, u32> {
        let mut answer = 0u32;
        self.query(
            WinHttp::WINHTTP_OPTION_IS_PROXY_CONNECT_RESPONSE,
            &mut answer,
        )?;
        Ok(answer != 0)
    }

    /// Whether the request has the certificate of a server
    /// (`WINHTTP_OPTION_SERVER_CERT_CONTEXT`). WinHTTP has none before a TLS handshake; any error
    /// reads as none.
    fn has_certificate(&self) -> bool {
        let mut certificate = 0usize;
        let asked = self.query(
            WinHttp::WINHTTP_OPTION_SERVER_CERT_CONTEXT,
            &mut certificate,
        );
        if asked.is_err() || certificate == 0 {
            return false;
        }
        // SAFETY: WinHTTP just wrote a pointer to a certificate context that is the caller's to
        // free (the option's page); this frees it once, and nothing reads it.
        let _ = unsafe { CertFreeCertificateContext(ptr::with_exposed_provenance(certificate)) };
        true
    }

    /// Reads an option of one word into `value`; its Win32 error.
    fn query<T: Word>(&self, option: u32, value: &mut T) -> Result<(), u32> {
        let mut len = u32::try_from(size_of::<T>()).map_err(|_| INTERNAL)?;
        // SAFETY: the handle is live, and `value` is writable for `len` bytes, its size. A `Word`
        // is valid with any bytes, so an option that writes fewer leaves it valid.
        let read = unsafe {
            WinHttp::WinHttpQueryOption(
                self.handle.as_ptr(),
                option,
                Some(ptr::from_mut(value).cast()),
                &raw mut len,
            )
        };
        read.map_err(|error| win32_error(&error))
    }

    /// Reads the response's head into `text`, or only its length into `bytes`.
    fn query_head(&self, text: Option<&mut Vec<u16>>, bytes: &mut u32) -> Result<(), u32> {
        let buffer = text.map(|text| {
            *bytes = u32::try_from(size_of_val(text.as_slice())).unwrap_or(0);
            text.as_mut_ptr().cast::<c_void>()
        });
        // SAFETY: the handle is live; the buffer is null or writable for `bytes` bytes, its length;
        // null is a documented value of the name and the index.
        let read = unsafe {
            WinHttp::WinHttpQueryHeaders(
                self.handle.as_ptr(),
                WinHttp::WINHTTP_QUERY_RAW_HEADERS_CRLF,
                PCWSTR::null(),
                buffer,
                bytes,
                ptr::null_mut(),
            )
        };
        read.map_err(|error| win32_error(&error))
    }
}

// Declared here because the bindings' own needs the `windows` feature
// `Win32_Security_Cryptography`. `wincrypt.h`: `BOOL CertFreeCertificateContext(PCCERT_CONTEXT
// pCertContext)`, which takes null too.
windows::core::link!("crypt32.dll" "system" fn CertFreeCertificateContext(context: *const c_void) -> windows::core::BOOL);

/// `WINHTTP_STATUS_CALLBACK`: a report on a request, on a thread of WinHTTP's or on the pool
/// thread inside a call. It changes the progress and returns; a write that is about to go out on a
/// connection not made for it, or a second time, is closed here. No panic leaves it.
///
/// # Safety
///
/// Called by WinHTTP for a handle that `attach` prepared, with that handle's context, and with
/// `information` as the page describes it for `status`. `HANDLE_CLOSING` comes once and last.
unsafe extern "system" fn on_status(
    handle: *mut c_void,
    context: usize,
    status: u32,
    information: *mut c_void,
    len: u32,
) {
    if context == 0 {
        return;
    }
    let context = ptr::with_exposed_provenance::<Context>(context);
    let done = catch_unwind(AssertUnwindSafe(|| {
        if status == WinHttp::WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
            // SAFETY: the count `attach` gave the handle, taken back once: this report comes once,
            // and no other comes after it or runs beside it (the callback's page).
            drop(unsafe { Arc::from_raw(context) });
            return;
        }
        // SAFETY: the handle's count keeps the context alive until `HANDLE_CLOSING`. Only the
        // progress is used, never the buffer.
        let progress = unsafe { &(*context).progress };
        // SAFETY: `information` and `len` are the callback's own, for this `status`.
        let number = || unsafe { number_of(status, information, len) };
        let has_to_close =
            Report::of(status, len, number).is_some_and(|report| progress.take(report));
        if has_to_close {
            // SAFETY: `context` came from `into_raw`, and the handle's count keeps it alive here:
            // this report is not `HANDLE_CLOSING`, which comes last. The new `Arc` owns the count
            // added for it, not the handle's, so the context lives to the end of this block
            // whatever the close brings.
            let context = unsafe {
                Arc::increment_strong_count(context);
                Arc::from_raw(context)
            };
            close_in_the_report(handle, &context);
        }
    }));
    if let Err(payload) = done {
        drop_panic_payload(payload);
    }
}

/// Closes the request `handle` inside one of its reports, unless its [`Request`] closes it already,
/// at a cancel or a deadline. The close asks WinHTTP to cancel the send, which "may complete
/// successfully rather than being cancelled" ("Concurrency in WinHTTP"), so the server may have got
/// the request. The half does not send it again either way, and answers `ErrorCode::Io`.
fn close_in_the_report(handle: *mut c_void, context: &Context) {
    if !context.closing.begin() {
        return;
    }
    // SAFETY: the callback got the handle for a report that is not its last, so it is live, and
    // `begin` lets one of its two owners close it, once. "Concurrency in WinHTTP" allows it here,
    // also while the pool thread is inside a call on the handle: an asynchronous request's handle
    // may be closed "if the application is inside an informational or completion callback for that
    // handle". ("About WinHTTP" cautions that WinHTTP is not reentrant but in a completion
    // callback; the page above names both kinds for the close.) The pool thread is about to start
    // nothing on the handle, or `take` would not have said to close, and `Progress::start` refuses
    // from then on.
    let _ = unsafe { WinHttp::WinHttpCloseHandle(handle) };
    context.closing.end();
    context.progress.give_up();
}

/// The error of a `REQUEST_ERROR` report, or the bytes written of a `WRITE_COMPLETE` one; `None`
/// when WinHTTP gives none. The callback's page gives no length for the second, so a report whose
/// length is not a `DWORD`'s is one with no count.
///
/// # Safety
///
/// `information` is null or points to `len` readable bytes: the structure the callback's page
/// names for `status`.
unsafe fn number_of(status: u32, information: *const c_void, len: u32) -> Option<u32> {
    let has =
        |size: usize| !information.is_null() && usize::try_from(len).is_ok_and(|len| len >= size);
    if status == WinHttp::WINHTTP_CALLBACK_STATUS_REQUEST_ERROR {
        if !has(size_of::<WinHttp::WINHTTP_ASYNC_RESULT>()) {
            return None;
        }
        // SAFETY: not null and long enough, checked above; read with no claim on its alignment.
        let result =
            unsafe { ptr::read_unaligned(information.cast::<WinHttp::WINHTTP_ASYNC_RESULT>()) };
        return Some(result.dwError);
    }
    if !has(size_of::<u32>()) {
        return None;
    }
    // SAFETY: not null and long enough, checked above; read with no claim on its alignment.
    Some(unsafe { ptr::read_unaligned(information.cast::<u32>()) })
}
