//! One request at a time over WinHTTP in its asynchronous form, with every report kept.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Networking::WinHttp;
use windows::core::PCWSTR;

const LONG: Duration = Duration::from_secs(15);
const READ: usize = 64 * 1024;
/// Every body is a piece of this.
static BODY: [u8; 128 * 1024] = [0x62; 128 * 1024];

pub struct Handle(*mut c_void);

// SAFETY: a WinHTTP handle belongs to no thread; this value closes it once.
unsafe impl Send for Handle {}
// SAFETY: threads share a session only to make connections from it, as the half does.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is live, and this is its last use.
        let _ = unsafe { WinHttp::WinHttpCloseHandle(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn win32(error: &windows::core::Error) -> u32 {
    error.code().0.cast_unsigned() & 0xFFFF
}

/// One option: its number and its words of 32 bits.
pub type Setting = (u32, Vec<u32>);

/// Sets `setting` on `handle`; its Win32 error.
fn set(handle: *mut c_void, (option, words): &Setting) -> Result<(), u32> {
    let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
    // SAFETY: the handle is live, and WinHTTP copies the bytes.
    let set = unsafe { WinHttp::WinHttpSetOption(Some(handle), *option, Some(&bytes)) };
    set.map_err(|error| win32(&error))
}

/// A session as the half opens one, or one with no proxy, and the error of each of `settings`.
pub fn session(is_direct: bool, settings: &[Setting]) -> (Handle, Vec<Result<(), u32>>) {
    let access = if is_direct {
        WinHttp::WINHTTP_ACCESS_TYPE_NO_PROXY
    } else {
        WinHttp::WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
    };
    let open = |flags| {
        // SAFETY: every text is null, a documented value for these access types.
        unsafe {
            WinHttp::WinHttpOpen(
                PCWSTR::null(),
                access,
                PCWSTR::null(),
                PCWSTR::null(),
                flags,
            )
        }
    };
    let mut raw = open(WinHttp::WINHTTP_FLAG_SECURE_DEFAULTS);
    if raw.is_null() {
        println!("  this Windows does not know WINHTTP_FLAG_SECURE_DEFAULTS");
        raw = open(WinHttp::WINHTTP_FLAG_ASYNC);
        assert!(!raw.is_null(), "a session");
        set(raw, &(WinHttp::WINHTTP_OPTION_SECURE_PROTOCOLS, vec![0x800])).expect("TLS 1.2");
    }
    let session = Handle(raw);
    let mut answers = vec![];
    for setting in settings {
        answers.push(set(raw, setting));
    }
    (session, answers)
}

/// The error of `setting` on a request that is never sent.
pub fn try_on_request(session: &Handle, setting: &Setting) -> Result<(), u32> {
    let (_connection, request) = open(session, "localhost", 443, "GET", "/");
    set(request.0, setting)
}

fn open(session: &Handle, host: &str, port: u16, verb: &str, path: &str) -> (Handle, Handle) {
    let (host, verb, path) = (wide(host), wide(verb), wide(path));
    // SAFETY: the session is live, the texts end in a NUL and are copied by the calls.
    let connection =
        Handle(unsafe { WinHttp::WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0) });
    assert!(!connection.0.is_null(), "a connection handle");
    // SAFETY: as above, and null is a documented value of the other texts.
    let request = Handle(unsafe {
        WinHttp::WinHttpOpenRequest(
            connection.0,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            WinHttp::WINHTTP_FLAG_SECURE,
        )
    });
    assert!(!request.0.is_null(), "a request handle");
    (connection, request)
}

/// What the callback does the first time a report comes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Nothing,
    /// Sleeps in the report of this status.
    Sleep(u32, Duration),
    /// Closes the request in `SENDING_REQUEST` when no connection was made for it.
    CloseIfKept,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Body {
    None,
    /// Handed over after the headers, in two halves.
    Written(usize),
    /// Handed over with the headers.
    Optional(usize),
}

impl Body {
    fn len(self) -> usize {
        match self {
            Body::None => 0,
            Body::Written(len) | Body::Optional(len) => len,
        }
    }
}

pub struct Ask<'a> {
    pub session: &'a Handle,
    pub host: &'a str,
    pub port: u16,
    pub verb: &'a str,
    pub path: &'a str,
    pub body: Body,
    pub settings: &'a [Setting],
    pub act: Act,
}

/// What WinHTTP said of a request on its connection (`WINHTTP_OPTION_REQUEST_STATS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    pub flags: u64,
    pub index: u32,
}

#[derive(Default)]
pub struct Told {
    pub error: u32,
    /// The callback closed the request.
    pub is_closed: bool,
    pub bytes: usize,
    /// Each status the callback got, in its order.
    pub reports: Vec<u32>,
    /// The end of the sleep of [`Act::Sleep`].
    pub slept_until: Option<Instant>,
    /// After the headers went out, before any byte of a [`Body::Written`].
    pub before_the_body: Option<Stats>,
    pub at_the_end: Option<Stats>,
    /// The marks of `WINHTTP_REQUEST_TIME_ENTRY`; empty for a request the callback closed.
    pub times: Vec<u64>,
    /// The TLS version Schannel names, 0 where it is not known.
    pub tls: u32,
    /// From before the request handle was opened.
    pub took: Duration,
    /// Opening the handles and setting the options.
    pub opening: Duration,
    /// Reading the server's certificate.
    pub certificate: Duration,
}

impl Told {
    /// Whether a connection was made for the request, by its reports.
    pub fn has_connected(&self) -> bool {
        self.reports
            .contains(&WinHttp::WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER)
    }
}

#[derive(Default)]
struct Record {
    ended: Option<Result<u32, u32>>,
    is_gone: bool,
    has_acted: bool,
    reports: Vec<u32>,
    slept_until: Option<Instant>,
}

struct Context {
    act: Act,
    record: Mutex<Record>,
    changed: Condvar,
    is_closed: AtomicBool,
    buffer: UnsafeCell<Vec<u8>>,
}

impl Context {
    fn lock(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `call` and waits for the report of its end; the bytes read, or a Win32 error.
    fn run(&self, call: impl FnOnce() -> windows::core::Result<()>) -> Result<u32, u32> {
        self.lock().ended = None;
        let started = call();
        if let Err(error) = started {
            return Err(win32(&error));
        }
        let start = Instant::now();
        let mut record = self.lock();
        loop {
            if let Some(ended) = record.ended.take() {
                return ended;
            }
            if record.is_gone {
                return Err(WinHttp::ERROR_WINHTTP_OPERATION_CANCELLED);
            }
            assert!(start.elapsed() < LONG, "no report: {:?}", record.reports);
            record = self
                .changed
                .wait_timeout(record, LONG)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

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
    let raw = ptr::with_exposed_provenance::<Context>(context);
    // SAFETY: the count that `send` gave the handle lives until `HANDLE_CLOSING`.
    let context = unsafe { &*raw };
    let mut record = context.lock();
    record.reports.push(status);
    let is_kept = !record
        .reports
        .contains(&WinHttp::WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER);
    match context.act {
        Act::Sleep(at, time) if at == status && !record.has_acted => {
            record.has_acted = true;
            drop(record);
            std::thread::sleep(time);
            record = context.lock();
            record.slept_until = Some(Instant::now());
        }
        Act::CloseIfKept
            if status == WinHttp::WINHTTP_CALLBACK_STATUS_SENDING_REQUEST
                && is_kept
                && !record.has_acted =>
        {
            record.has_acted = true;
            drop(record);
            context.is_closed.store(true, Ordering::SeqCst);
            // SAFETY: the handle is live: its owner looks at `is_closed` and closes nothing.
            let _ = unsafe { WinHttp::WinHttpCloseHandle(handle) };
            return;
        }
        _ => {}
    }
    match status {
        WinHttp::WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
        | WinHttp::WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE
        | WinHttp::WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => record.ended = Some(Ok(0)),
        WinHttp::WINHTTP_CALLBACK_STATUS_READ_COMPLETE => record.ended = Some(Ok(len)),
        WinHttp::WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => {
            // SAFETY: for this status it points to this structure (the callback's page).
            let result =
                unsafe { ptr::read_unaligned(information.cast::<WinHttp::WINHTTP_ASYNC_RESULT>()) };
            record.ended = Some(Err(result.dwError));
        }
        WinHttp::WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING => {
            record.is_gone = true;
            context.changed.notify_all();
            drop(record);
            // SAFETY: the handle's count, taken back once, at its last report.
            drop(unsafe { Arc::from_raw(raw) });
            return;
        }
        _ => return,
    }
    context.changed.notify_all();
}

impl Ask<'_> {
    pub fn send(&self) -> Told {
        let mut told = Told::default();
        let start = Instant::now();
        let (_connection, request) = open(self.session, self.host, self.port, self.verb, self.path);
        for setting in self.settings {
            set(request.0, setting).unwrap_or_else(|error| panic!("{setting:?}: {error}"));
        }
        let context = Arc::new(Context {
            act: self.act,
            record: Mutex::default(),
            changed: Condvar::new(),
            is_closed: AtomicBool::new(false),
            buffer: UnsafeCell::new(vec![0; READ]),
        });
        let held = Arc::into_raw(Arc::clone(&context)).expose_provenance();
        let word = held.to_ne_bytes();
        // SAFETY: the handle is live, and WinHTTP copies the word.
        unsafe {
            WinHttp::WinHttpSetOption(
                Some(request.0),
                WinHttp::WINHTTP_OPTION_CONTEXT_VALUE,
                Some(&word),
            )
        }
        .expect("the context is taken");
        // SAFETY: the handle is live and the function lives as long as the program.
        unsafe {
            WinHttp::WinHttpSetStatusCallback(
                request.0,
                Some(on_status),
                WinHttp::WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS,
                0,
            )
        };
        told.opening = start.elapsed();
        if let Err(error) = self.steps(&request, &context, held, &mut told) {
            told.error = error;
        }
        told.took = start.elapsed();
        told.is_closed = context.is_closed.load(Ordering::SeqCst);
        if told.is_closed {
            // The callback closed it.
            std::mem::forget(request);
        } else {
            told.at_the_end = stats(&request);
            told.times = times(&request).to_vec();
            told.tls = tls(&request);
            let before = Instant::now();
            certificate(&request);
            told.certificate = before.elapsed();
            drop(request);
        }
        let mut record = context.lock();
        told.slept_until = record.slept_until;
        told.reports = std::mem::take(&mut record.reports);
        drop(record);
        told
    }

    fn steps(
        &self,
        request: &Handle,
        context: &Context,
        held: usize,
        told: &mut Told,
    ) -> Result<(), u32> {
        let total = self.body.len() as u32;
        let (optional, now) = match self.body {
            Body::Optional(len) => (Some(BODY.as_ptr().cast::<c_void>()), len as u32),
            _ => (None, 0),
        };
        // SAFETY: the handle is live, and the body is static.
        context.run(|| unsafe {
            WinHttp::WinHttpSendRequest(request.0, None, optional, now, total, held)
        })?;
        if context.is_closed.load(Ordering::SeqCst) {
            return Err(WinHttp::ERROR_WINHTTP_OPERATION_CANCELLED);
        }
        if let Body::Written(len) = self.body {
            told.before_the_body = stats(request);
            for piece in [&BODY[..len / 2], &BODY[len / 2..len]] {
                // SAFETY: the handle is live, and the body is static.
                let written = context.run(|| unsafe {
                    WinHttp::WinHttpWriteData(
                        request.0,
                        Some(piece.as_ptr().cast()),
                        piece.len() as u32,
                        ptr::null_mut(),
                    )
                });
                // The half asks for an early answer after a write that failed.
                if written.is_err() {
                    break;
                }
            }
        }
        // SAFETY: the handle is live, and the second argument is reserved.
        context
            .run(|| unsafe { WinHttp::WinHttpReceiveResponse(request.0, ptr::null_mut()) })?;
        loop {
            // SAFETY: the handle is live, and only this operation uses the buffer, which the
            // context keeps until the handle's last report.
            let count = context.run(|| unsafe {
                let buffer = (*context.buffer.get()).as_mut_ptr();
                WinHttp::WinHttpReadData(request.0, buffer.cast(), READ as u32, ptr::null_mut())
            })?;
            if count == 0 {
                return Ok(());
            }
            told.bytes += count as usize;
        }
    }
}

/// Reads an option into `value`, which any bytes make valid; whether it is known.
fn query<T>(request: &Handle, option: u32, value: &mut T) -> Result<(), u32> {
    let mut len = size_of::<T>() as u32;
    // SAFETY: the handle is live, and the value is writable for its size.
    let read = unsafe {
        WinHttp::WinHttpQueryOption(
            request.0,
            option,
            Some(ptr::from_mut(value).cast()),
            &raw mut len,
        )
    };
    read.map_err(|error| win32(&error))
}

fn stats(request: &Handle) -> Option<Stats> {
    let mut stats = WinHttp::WINHTTP_REQUEST_STATS {
        cStats: WinHttp::WinHttpRequestStatLast.0.cast_unsigned(),
        ..Default::default()
    };
    query(request, WinHttp::WINHTTP_OPTION_REQUEST_STATS, &mut stats).ok()?;
    Some(Stats {
        flags: stats.ullFlags,
        index: stats.ulIndex,
    })
}

fn times(request: &Handle) -> [u64; 64] {
    let mut times = WinHttp::WINHTTP_REQUEST_TIMES {
        cTimes: WinHttp::WinHttpRequestTimeLast.0.cast_unsigned(),
        ..Default::default()
    };
    let _ = query(request, WinHttp::WINHTTP_OPTION_REQUEST_TIMES, &mut times);
    times.rgullTimes
}

/// The first word of `WINHTTP_SECURITY_INFO`, `SecPkgContext_ConnectionInfo::dwProtocol`.
fn tls(request: &Handle) -> u32 {
    let mut info = [0u32; 512];
    let read = query(request, WinHttp::WINHTTP_OPTION_SECURITY_INFO, &mut info);
    read.map_or(0, |()| info[0])
}

windows::core::link!("crypt32.dll" "system" fn CertFreeCertificateContext(context: *const c_void) -> windows::core::BOOL);
windows::core::link!("kernel32.dll" "system" fn QueryPerformanceFrequency(frequency: *mut i64) -> windows::core::BOOL);

fn certificate(request: &Handle) {
    let mut certificate = 0usize;
    let asked = query(
        request,
        WinHttp::WINHTTP_OPTION_SERVER_CERT_CONTEXT,
        &mut certificate,
    );
    if asked.is_ok() && certificate != 0 {
        // SAFETY: WinHTTP wrote a context that is the caller's to free, once.
        let _ = unsafe { CertFreeCertificateContext(ptr::with_exposed_provenance(certificate)) };
    }
}

/// Ticks of the performance counter in one microsecond.
pub fn ticks_per_us() -> f64 {
    let mut frequency = 0;
    // SAFETY: the pointer is to a writable value.
    let _ = unsafe { QueryPerformanceFrequency(&raw mut frequency) };
    frequency as f64 / 1e6
}
