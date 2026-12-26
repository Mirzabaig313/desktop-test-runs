//! `libcurl`'s C functions, found at run time with `dlopen`, so a machine without the library runs
//! the app and has no HTTPS, not an app that does not load.
//!
//! Signatures and layouts are those of `curl/curl.h` and `curl/easy.h` (read in 8.14.1, whose
//! lines are named; the same in 7.81.0). libcurl keeps them for every `libcurl.so.4`.

use std::ffi::{CStr, c_char, c_int, c_long, c_uint, c_void};
use std::ptr::NonNull;

use crate::curl_rules::codes::OK;
use crate::curl_rules::load::{Loader, Version};

unsafe extern "C" {
    /// `void *dlopen(const char *filename, int flags)`, `dlfcn.h`.
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    /// `void *dlsym(void *handle, const char *symbol)`, `dlfcn.h`: the symbol's address, or null.
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// `RTLD_NOW`, `bits/dlfcn.h`: bind every symbol when the library is opened.
const RTLD_NOW: c_int = 2;

/// `CURL_GLOBAL_ALL` (`curl/curl.h:3023`).
const GLOBAL_ALL: c_long = 3;
/// `CURLVERSION_FIRST` (`curl/curl.h:3098`): the fields [`VersionInfo`] names are in every one.
const VERSION_FIRST: c_int = 0;
/// `CURL_VERSION_THREADSAFE` (`curl/curl.h:3219`).
const THREAD_SAFE: c_int = 1 << 30;

/// Where the system lists the process's threads, one entry each (`proc_pid_task(5)`).
const THREADS: &str = "/proc/self/task";

/// `CURL`, opaque (`curl/curl.h:111`).
#[repr(C)]
pub(super) struct Curl([u8; 0]);

/// `struct curl_slist` (`curl/curl.h:2801`).
#[repr(C)]
pub(super) struct CurlSlist {
    pub(super) data: *mut c_char,
    pub(super) next: *mut CurlSlist,
}

/// The first fields of `struct curl_version_info_data` (`curl/curl.h:3120`).
#[repr(C)]
struct VersionInfo {
    age: c_int,
    version: *const c_char,
    version_num: c_uint,
    host: *const c_char,
    features: c_int,
}

/// The functions used, each with its C signature.
#[derive(Clone, Copy)]
pub(super) struct Library {
    /// `curl/curl.h:2754`.
    global_init: unsafe extern "C" fn(c_long) -> c_int,
    /// `curl/curl.h:3229`.
    version_info: unsafe extern "C" fn(c_int) -> *const VersionInfo,
    /// `curl/easy.h:41`.
    pub(super) easy_init: unsafe extern "C" fn() -> *mut Curl,
    /// `curl/easy.h:42`, C-variadic: its third argument has the type the option's page names.
    pub(super) easy_setopt: unsafe extern "C" fn(*mut Curl, c_int, ...) -> c_int,
    /// `curl/easy.h:43`.
    pub(super) easy_perform: unsafe extern "C" fn(*mut Curl) -> c_int,
    /// `curl/easy.h:87`.
    pub(super) easy_reset: unsafe extern "C" fn(*mut Curl),
    /// `curl/easy.h:44`.
    pub(super) easy_cleanup: unsafe extern "C" fn(*mut Curl),
    /// `curl/curl.h:2856`.
    pub(super) slist_append: unsafe extern "C" fn(*mut CurlSlist, *const c_char) -> *mut CurlSlist,
    /// `curl/curl.h:2866`.
    pub(super) slist_free_all: unsafe extern "C" fn(*mut CurlSlist),
}

impl Library {
    /// The library `name` with every function found, or `None` when it is not installed or lacks
    /// one.
    pub(super) fn open(name: &CStr) -> Option<Library> {
        // SAFETY: `name` is NUL-terminated. The handle is never closed, so the library stays
        // loaded, and every address found in it valid, for the life of the process. Loading runs
        // the initialisers of the system's libcurl and of the libraries it links, trusted as
        // every program on the system trusts them.
        let handle = NonNull::new(unsafe { dlopen(name.as_ptr(), RTLD_NOW) })?;
        // SAFETY: `handle` is live and never closed, and each name is NUL-terminated.
        let address = |name: &CStr| unsafe { dlsym(handle.as_ptr(), name.as_ptr()) };
        // SAFETY: each field's type is the C signature libcurl's headers give the function of
        // that name, and the address is null or that function's, for the life of the process.
        unsafe {
            Some(Library {
                global_init: function(address(c"curl_global_init"))?,
                version_info: function(address(c"curl_version_info"))?,
                easy_init: function(address(c"curl_easy_init"))?,
                easy_setopt: function(address(c"curl_easy_setopt"))?,
                easy_perform: function(address(c"curl_easy_perform"))?,
                easy_reset: function(address(c"curl_easy_reset"))?,
                easy_cleanup: function(address(c"curl_easy_cleanup"))?,
                slist_append: function(address(c"curl_slist_append"))?,
                slist_free_all: function(address(c"curl_slist_free_all"))?,
            })
        }
    }

    /// The library's version; 0, which is under every floor, when it names none. For the load
    /// only.
    pub(super) fn version(&self) -> Version {
        let missing = Version {
            number: 0,
            is_thread_safe: false,
        };
        // SAFETY: `curl_version_info` takes a number and answers a pointer to the library's own
        // static struct, or null. Each call writes that struct, so no other call may run: the one
        // caller is the load, once in the process under its `OnceLock` (`super::LIBRARY`), before
        // any handle is made. It comes before the global init because its answer says whether the
        // init may run beside other threads.
        let info = unsafe { (self.version_info)(VERSION_FIRST) };
        if info.is_null() {
            return missing;
        }
        // SAFETY: `info` points to the library's live struct, whose first fields are these in
        // every version. Both are copied out, with no reference to memory libcurl can write.
        let (number, features) = unsafe {
            (
                (&raw const (*info).version_num).read(),
                (&raw const (*info).features).read(),
            )
        };
        Version {
            number,
            is_thread_safe: features & THREAD_SAFE != 0,
        }
    }
}

/// The function at `address`, or `None` for null.
///
/// # Safety
/// `address` is null or the address of a function whose `extern "C"` function pointer type is
/// `F`, valid for the life of the process.
unsafe fn function<F: Copy>(address: *mut c_void) -> Option<F> {
    const {
        assert!(size_of::<F>() == size_of::<*mut c_void>());
    }
    if address.is_null() {
        return None;
    }
    // SAFETY: `address` is not null and is a function of type `F` (the caller's duty); the two
    // have one size, checked above.
    Some(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) })
}

/// This process and its system.
pub(super) struct System;

impl Loader for System {
    type Library = Library;

    fn key_log_is_set(&self) -> bool {
        crate::half::key_log_is_set()
    }

    fn open(&self, name: &'static CStr) -> Option<Library> {
        Library::open(name)
    }

    fn version(&self, library: &Library) -> Version {
        library.version()
    }

    fn threads(&self) -> Option<usize> {
        Some(std::fs::read_dir(THREADS).ok()?.count())
    }

    fn init(&self, library: &Library) -> bool {
        // SAFETY: `curl_global_init` needs a thread-safe library or a process with one thread,
        // which `load` checked, and runs once, under the `OnceLock` of the only caller.
        unsafe { (library.global_init)(GLOBAL_ALL) == OK }
    }
}
