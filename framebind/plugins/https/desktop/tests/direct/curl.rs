//! libcurl's easy interface called directly, as a program with no framework calls it: the same
//! library the half loads, with the options that matter for the comparison and nothing else.

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_void};
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::OnceLock;

use super::requests::Place;
use super::{Answer, KEPT};

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_NOW: c_int = 2;
const GLOBAL_ALL: c_long = 3;

// The options' and the info's numbers, `curl/curl.h`.
const WRITEDATA: c_int = 10_001;
const URL: c_int = 10_002;
const WRITEFUNCTION: c_int = 20_011;
const HEADERDATA: c_int = 10_029;
const SSLVERSION: c_int = 32;
const FOLLOWLOCATION: c_int = 52;
const HEADERFUNCTION: c_int = 20_079;
const CAPATH: c_int = 10_097;
const NOSIGNAL: c_int = 99;
const ACCEPT_ENCODING: c_int = 10_102;
const TIMEOUT_MS: c_int = 155;
const CAINFO_BLOB: c_int = 40_309;
const PROTOCOLS_STR: c_int = 10_318;
const RESPONSE_CODE: c_int = 0x20_00_02;
const NUM_CONNECTS: c_int = 0x20_00_1A;
const TLS_1_2: c_long = 6;

/// `struct curl_blob`, whose flag 1 has libcurl copy the bytes.
#[repr(C)]
struct Blob {
    data: *const c_void,
    len: usize,
    flags: c_uint,
}

type DataFunction = unsafe extern "C" fn(*const c_char, usize, usize, *mut c_void) -> usize;

#[derive(Clone, Copy)]
struct Library {
    global_init: unsafe extern "C" fn(c_long) -> c_int,
    version: unsafe extern "C" fn() -> *const c_char,
    init: unsafe extern "C" fn() -> *mut c_void,
    setopt: unsafe extern "C" fn(*mut c_void, c_int, ...) -> c_int,
    perform: unsafe extern "C" fn(*mut c_void) -> c_int,
    getinfo: unsafe extern "C" fn(*mut c_void, c_int, ...) -> c_int,
    cleanup: unsafe extern "C" fn(*mut c_void),
}

fn library() -> Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    *LIBRARY.get_or_init(|| {
        // SAFETY: a NUL-terminated name; the library is never closed.
        let handle = unsafe { dlopen(c"libcurl.so.4".as_ptr(), RTLD_NOW) };
        assert!(!handle.is_null(), "libcurl.so.4 is installed");
        let find = |name: &CStr| {
            // SAFETY: the handle is live and the name NUL-terminated.
            let address = unsafe { dlsym(handle, name.as_ptr()) };
            assert!(!address.is_null(), "{name:?}");
            address
        };
        // SAFETY: each field's type is the C signature `curl/curl.h` and `curl/easy.h` give that name.
        let library = unsafe {
            Library {
                global_init: function(find(c"curl_global_init")),
                version: function(find(c"curl_version")),
                init: function(find(c"curl_easy_init")),
                setopt: function(find(c"curl_easy_setopt")),
                perform: function(find(c"curl_easy_perform")),
                getinfo: function(find(c"curl_easy_getinfo")),
                cleanup: function(find(c"curl_easy_cleanup")),
            }
        };
        // SAFETY: the libcurl here says it is thread-safe, and counts its initialisations.
        assert_eq!(unsafe { (library.global_init)(GLOBAL_ALL) }, 0);
        library
    })
}

/// The function at `address`.
///
/// # Safety
/// `address` is a function's whose `extern "C"` pointer type is `F`.
unsafe fn function<F: Copy>(address: *mut c_void) -> F {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) }
    // SAFETY: the caller's duty; the two have one size.
    unsafe { std::mem::transmute_copy(&address) }
}

/// Loads and initialises the library, as the first half of a process does.
pub fn load() {
    library();
}

/// The library and those under it, by name and version.
pub fn version() -> String {
    // SAFETY: a static NUL-terminated string of the library's.
    let text = unsafe { CStr::from_ptr((library().version)()) };
    text.to_string_lossy().into_owned()
}

/// One easy handle with its options set once.
pub struct Client(NonNull<c_void>);

// SAFETY: a handle may move between threads and is used by one at a time (`&mut self`).
unsafe impl Send for Client {}

impl Client {
    /// A handle that trusts the certificate of `place` alone.
    pub fn new(place: &Place) -> Client {
        let library = library();
        // SAFETY: the library is initialised.
        let handle = NonNull::new(unsafe { (library.init)() }).expect("a handle");
        let blob = Blob {
            data: place.pem.as_ptr().cast(),
            len: place.pem.len(),
            flags: 1,
        };
        let (set, curl) = (library.setopt, handle.as_ptr());
        // SAFETY: the handle is live, and each value has the type its option's page names; strings
        // and the certificate are copied.
        let codes = unsafe {
            [
                set(curl, PROTOCOLS_STR, c"https".as_ptr()),
                set(curl, FOLLOWLOCATION, c_long::from(0)),
                set(curl, SSLVERSION, TLS_1_2),
                set(curl, CAPATH, ptr::null::<c_char>()),
                set(curl, CAINFO_BLOB, ptr::from_ref(&blob)),
                set(curl, NOSIGNAL, c_long::from(1)),
                set(curl, TIMEOUT_MS, c_long::from(10_000)),
                set(curl, ACCEPT_ENCODING, c"".as_ptr()),
                set(curl, WRITEFUNCTION, on_body as DataFunction),
                set(curl, HEADERFUNCTION, on_header as DataFunction),
            ]
        };
        assert_eq!(codes, [0; 10], "every option is taken");
        Client(handle)
    }

    /// The answer to a `GET` of `path`.
    pub fn get(&mut self, place: &Place, path: &str) -> Answer {
        let (library, curl) = (library(), self.0.as_ptr());
        let url = CString::new(format!("https://localhost:{}{path}", place.port)).expect("no NUL");
        let mut answer = Answer {
            status: 0,
            kept: vec![None; KEPT.len()],
            body: Vec::new(),
        };
        let context: *mut c_void = ptr::from_mut(&mut answer).cast();
        let mut status: c_long = 0;
        // SAFETY: the handle is live; the URL is copied; the answer outlives the transfer, and
        // nothing else uses it meanwhile; the info is a `long`.
        let codes = unsafe {
            [
                (library.setopt)(curl, URL, url.as_ptr()),
                (library.setopt)(curl, WRITEDATA, context),
                (library.setopt)(curl, HEADERDATA, context),
                (library.perform)(curl),
                (library.getinfo)(curl, RESPONSE_CODE, &raw mut status),
            ]
        };
        assert_eq!(codes, [0; 5], "the request went through");
        answer.status = u32::try_from(status).expect("a status");
        answer
    }

    /// How many connections the last request made.
    pub fn connections_made(&self) -> i64 {
        let mut made: c_long = 0;
        // SAFETY: the handle is live, and the info is a `long`.
        let code = unsafe { (library().getinfo)(self.0.as_ptr(), NUM_CONNECTS, &raw mut made) };
        assert_eq!(code, 0);
        made
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: the handle is live, and this is its last use.
        unsafe { (library().cleanup)(self.0.as_ptr()) }
    }
}

/// `CURLOPT_WRITEFUNCTION`.
unsafe extern "C" fn on_body(
    data: *const c_char,
    size: usize,
    count: usize,
    answer: *mut c_void,
) -> usize {
    // SAFETY: libcurl gives `size * count` live bytes, and the pointer `get` set.
    let (chunk, answer) = unsafe {
        (
            slice::from_raw_parts(data.cast::<u8>(), size * count),
            &mut *answer.cast::<Answer>(),
        )
    };
    if answer.body.is_empty() {
        let named = answer.kept[0].as_ref().and_then(|text| text.parse().ok());
        answer.body.reserve_exact(named.unwrap_or(0));
    }
    answer.body.extend_from_slice(chunk);
    chunk.len()
}

/// `CURLOPT_HEADERFUNCTION`.
unsafe extern "C" fn on_header(
    data: *const c_char,
    size: usize,
    count: usize,
    answer: *mut c_void,
) -> usize {
    // SAFETY: as in `on_body`.
    let (line, answer) = unsafe {
        (
            slice::from_raw_parts(data.cast::<u8>(), size * count),
            &mut *answer.cast::<Answer>(),
        )
    };
    if let Some((name, value)) = std::str::from_utf8(line)
        .ok()
        .and_then(|line| line.split_once(':'))
        && let Some(at) = KEPT.iter().position(|kept| kept.eq_ignore_ascii_case(name))
    {
        answer.kept[at] = Some(value.trim().to_owned());
    }
    line.len()
}
