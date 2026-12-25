//! The library on this machine: its functions, an option of each type, the header list and the
//! reuse of a handle. No test here reaches a network.

use std::ffi::c_int;
use std::ptr;
use std::sync::{Mutex, PoisonError};

use framebind_core::plugin::PlatformHalf as _;
use framebind_plugin_https::platform::{AllowedHosts, ErrorCode, accept};

use super::easy::Easy;
use super::library::{Curl, CurlSlist, Library, System};
use super::{CurlTransfer, LIBRARY, lock};
use crate::curl_rules::load::{LIBRARIES, Loader as _, MIN_VERSION, load};
use crate::curl_rules::settings::{Setting, option};
use crate::engine::{Exchange, Stack, Transfer};

/// The process's library, which every machine that runs these tests has.
fn library() -> Library {
    match LIBRARY.get_or_init(|| load(&System)) {
        Ok((library, _)) => *library,
        Err(why) => panic!("no libcurl on this machine: {why:?}"),
    }
}

fn set(easy: &Easy, setting: &Setting<'_>) -> c_int {
    // SAFETY: none of the settings the tests pass uses the list or the context.
    unsafe { easy.set(setting, ptr::null_mut(), ptr::null_mut()) }
}

#[test]
fn the_library_is_one_the_half_can_use() {
    assert!(transfer().version >= MIN_VERSION);
    assert!(Library::open(c"libframebind-no-such-library.so.4").is_none());
    // A library that is there and has none of the functions.
    assert!(Library::open(c"libc.so.6").is_none());
    assert!(System.threads().is_some_and(|threads| threads > 1));
}

#[test]
fn an_option_of_each_type_arrives_as_it_was_given() {
    for name in LIBRARIES {
        // Debian installs both; elsewhere the second is often missing.
        let Some(library) = Library::open(name) else {
            continue;
        };
        assert!(System.init(&library), "{name:?}");
        let easy = Easy::new(library).expect("a handle");
        // Each value libcurl refuses is refused only if it arrived whole.
        assert_eq!(set(&easy, &Setting::Long(option::NETRC, 0)), 0);
        assert_eq!(set(&easy, &Setting::Long(option::NETRC, 3)), 43);
        assert_eq!(set(&easy, &Setting::Long(option::NETRC, i32::MIN)), 43);
        let size = |value| set(&easy, &Setting::Size(option::POSTFIELDSIZE_LARGE, value));
        assert_eq!((size(5), size(1 << 40), size(-2)), (0, 0, 43));
        let text = |text| set(&easy, &Setting::Text(option::PROTOCOLS_STR, text));
        assert_eq!(text(c"https"), 0);
        assert_ne!(text(c"nosuch"), 0);
        assert_ne!(set(&easy, &Setting::Long(9_999, 0)), 0, "an unknown option");
    }
}

/// The client of a half that runs one call at once.
fn transfer() -> CurlTransfer {
    let library = library();
    let Some(Ok((_, version))) = LIBRARY.get() else {
        panic!("loaded above");
    };
    CurlTransfer {
        library,
        version: *version,
        concurrency: 1,
        anchor: None,
        idle: Mutex::new(Some(Vec::new())),
    }
}

#[test]
fn a_handle_is_kept_between_calls_up_to_the_bound_and_none_after_the_close() {
    let transfer = transfer();
    let idle = |transfer: &CurlTransfer| lock(&transfer.idle).as_ref().map(Vec::len);
    let (one, two) = (transfer.take(), transfer.take());
    transfer.give_back(one.expect("a handle"));
    transfer.give_back(two.expect("a handle"));
    assert_eq!(idle(&transfer), Some(1), "the concurrency bounds them");
    let running = transfer.take().expect("the kept one");
    assert_eq!(idle(&transfer), Some(0));
    transfer.close();
    transfer.give_back(running);
    assert_eq!(idle(&transfer), None, "a closed half keeps none");
}

#[test]
fn a_handle_whose_request_failed_is_not_kept_for_the_close() {
    let transfer = transfer();
    let hosts = AllowedHosts::new(&["localhost:1"]).expect("an entry");
    let mut wire = crate::tests::Wire::new(crate::tests::GET);
    wire.host = "localhost";
    wire.port = 1;
    for _ in 0..2 {
        let accepted = accept(wire.encode().into(), &hosts).unwrap_or_else(|_| panic!("it passes"));
        let stop = crate::engine::Stop::default();
        let mut exchange = Exchange::new(&accepted.kept, accepted.cap, &stop);
        let ended = transfer.perform(&accepted.task, &mut exchange);
        assert_eq!(ended, Err(ErrorCode::Connect));
        assert_eq!(lock(&transfer.idle).as_ref().map(Vec::len), Some(0));
    }
}

/// What the two functions below saw, for the one test that uses them.
static RELEASES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn released(what: String) {
    RELEASES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(what);
}

unsafe extern "C" fn watched_reset(handle: *mut Curl) {
    released("the handle is reset".to_owned());
    // SAFETY: the caller's handle, handed on as it came.
    unsafe { (library().easy_reset)(handle) }
}

unsafe extern "C" fn watched_free(list: *mut CurlSlist) {
    let (mut node, mut lines, mut left) = (list, 0, 0);
    while !node.is_null() {
        // SAFETY: `node` is of the live list the caller frees, and each line is NUL-terminated.
        unsafe {
            left += std::ffi::CStr::from_ptr((*node).data).count_bytes();
            node = (*node).next;
        }
        lines += 1;
    }
    released(format!("{lines} lines freed with {left} bytes left"));
    // SAFETY: the caller's list, handed on as it came.
    unsafe { (library().slist_free_all)(list) }
}

#[test]
fn the_handle_lets_go_of_a_request_before_its_header_list_is_wiped_and_freed() {
    let mut transfer = transfer();
    transfer.library.easy_reset = watched_reset;
    transfer.library.slist_free_all = watched_free;
    let wire = crate::tests::Wire::new(crate::tests::GET).header("Authorization", b"Bearer x");
    let mut task = crate::tests::task_of(&wire);
    task.url = zeroize::Zeroizing::new("https://localhost:1/".to_owned());
    let stop = crate::engine::Stop::default();
    let mut exchange = Exchange::new(&[], 10, &stop);
    let ended = transfer.perform(&task, &mut exchange);
    assert_eq!(ended, Err(ErrorCode::Connect));
    let seen = RELEASES.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(
        *seen,
        ["the handle is reset", "4 lines freed with 0 bytes left"]
    );
}

#[test]
fn a_url_of_another_scheme_is_not_sent() {
    let transfer = transfer();
    let mut task = crate::tests::task_of(&crate::tests::Wire::new(crate::tests::GET));
    // Port 1 refuses a connection, which would answer `Connect`; the file is there, and reading it
    // would end well.
    for url in [
        "http://localhost:1/",
        "ftp://localhost:1/",
        "file:///dev/null",
    ] {
        task.url = zeroize::Zeroizing::new(url.to_owned());
        let stop = crate::engine::Stop::default();
        let mut exchange = Exchange::new(&[], 10, &stop);
        let ended = transfer.perform(&task, &mut exchange);
        assert_eq!(ended, Err(ErrorCode::Io), "{url}");
    }
}

#[test]
fn a_half_made_twice_uses_one_library() {
    let made = || crate::HttpsHalf::new(&["a.example"], 1).expect("an entry");
    let (first, second) = (made(), made());
    assert_eq!((first.concurrency(), second.concurrency()), (1, 1));
    assert!(matches!(super::stack(1, None), Stack::Ready(_)));
}
