//! The session with no network: its settings read back, a start after the close, the URL's
//! read-back and its wipes, the stores' read-back, the body lent to the platform and the
//! test-only trust's match.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use framebind_plugin_https::platform::{AllowedHosts, TaskSpec, accept};
use framebind_test::free_spy::watch;
use objc2::rc::autoreleasepool;
use objc2_foundation::{
    NSHTTPCookieAcceptPolicy, NSString, NSURL, NSURLRequestCachePolicy, NSURLSessionConfiguration,
};

use super::config::{configuration, holds_stores};
use super::request::{BODIES_DROPPED, build, reads_back};
use super::{NsSession, Trust};
use crate::engine::{CallEvents, Session, StartError};
use crate::tests::MARKER;

/// A `GET` to `url` with no header and no body.
fn get(url: &str) -> TaskSpec {
    get_owned(url.to_owned())
}

/// A `GET` with no header and no body, and `url`, taken with no copy, in place of its checked
/// URL.
fn get_owned(url: String) -> TaskSpec {
    let mut w = framebind_core::plugin::Writer::new();
    w.u8(1).str("api.example.com").u32(443).u8(0).str("/");
    w.list_len(0).list_len(0);
    w.u32(10_000).u32(30_000).u32(1_024).none();
    let mut task = accepted(w.finish());
    task.url = zeroize::Zeroizing::new(url);
    task
}

/// The task of the SEND request `payload`, which passes the check.
fn accepted(payload: Vec<u8>) -> TaskSpec {
    let hosts = AllowedHosts::new(&["api.example.com"]).expect("a listed host");
    accept(payload.into(), &hosts)
        .expect("a checked request")
        .task
}

fn events() -> Arc<CallEvents> {
    Arc::new(CallEvents::new(Vec::new(), 1_024))
}

#[test]
fn the_session_has_the_designs_settings() {
    let session = NsSession::open(3, Arc::new(Trust::System)).expect("a session opens");
    let inner = session.inner().expect("open until closed");
    let config = inner.configuration();
    assert!(config.HTTPCookieStorage().is_none(), "no cookie store");
    assert!(config.URLCache().is_none(), "no URL cache");
    assert!(
        config.URLCredentialStorage().is_none(),
        "no credential store"
    );
    assert!(!config.HTTPShouldSetCookies());
    assert_eq!(
        config.HTTPCookieAcceptPolicy(),
        NSHTTPCookieAcceptPolicy::Never
    );
    assert_eq!(
        config.requestCachePolicy(),
        NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData
    );
    assert_eq!(config.HTTPMaximumConnectionsPerHost(), 3);
    assert!((config.timeoutIntervalForResource() - 300.0).abs() < f64::EPSILON);
    // The request's own `timeoutInterval` is the one idle bound for any deadline up to 300 s.
    assert!((config.timeoutIntervalForRequest() - 300.0).abs() < f64::EPSILON);
    assert!(!config.waitsForConnectivity());
    let queue = inner.delegateQueue();
    assert_eq!(queue.maxConcurrentOperationCount(), 1);
    assert_eq!(
        queue.name().map(|name| name.to_string()).as_deref(),
        Some("framebind-https")
    );
    session.close();
    assert!(
        session.inner().is_none(),
        "the close lets go of the session"
    );
}

#[test]
fn a_store_left_in_place_is_seen() {
    assert!(
        !holds_stores(&configuration(2)),
        "the half's configuration holds none"
    );
    let ephemeral = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    assert!(
        holds_stores(&ephemeral),
        "the ephemeral defaults are private stores"
    );
    for keep in 0..3 {
        let config = configuration(2);
        let ephemeral = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        match keep {
            0 => config.setHTTPCookieStorage(ephemeral.HTTPCookieStorage().as_deref()),
            1 => config.setURLCache(ephemeral.URLCache().as_deref()),
            _ => config.setURLCredentialStorage(ephemeral.URLCredentialStorage().as_deref()),
        }
        assert!(holds_stores(&config), "store {keep} is seen");
    }
}

#[test]
fn a_start_after_the_close_makes_no_task() {
    let session = NsSession::open(1, Arc::new(Trust::System)).expect("a session opens");
    session.close();
    let started = session.start(get("https://localhost:1/"), events());
    assert_eq!(started.err(), Some(StartError::Failed));
    // A second close does nothing.
    session.close();
}

#[test]
fn a_url_that_reads_back_differently_is_refused() {
    for (url, same) in [
        ("https://api.example.com/v1/items?q=1", true),
        ("https://api.example.com:8443/", true),
        ("https://api.example.com/a?", true),
        ("https://api.example.com/a b", false),
        ("https://api.example.com/a#frag", false),
        ("https://user@api.example.com/", false),
        ("https://api.example.com:443/", false),
        ("https://api.example.com\\@evil.example/", false),
        ("http://api.example.com/", false),
    ] {
        let parsed = NSURL::URLWithString(&NSString::from_str(url));
        let reads = parsed.is_some_and(|parsed| reads_back(&parsed, url));
        assert_eq!(reads, same, "{url}");
    }
    let session = NsSession::open(1, Arc::new(Trust::System)).expect("a session opens");
    let started = session.start(get("https://api.example.com/a b"), events());
    assert_eq!(started.err(), Some(StartError::UrlMismatch));
    session.close();
}

/// A checked `POST` of the marker to `api.example.com`, as the engine hands it to a session.
fn marked_post() -> TaskSpec {
    let mut w = framebind_core::plugin::Writer::new();
    w.u8(1).str("api.example.com").u32(443).u8(1).str("/upload");
    w.list_len(1).str("Content-Type").bytes(b"text/plain");
    w.list_len(0).u32(10_000).u32(30_000).u32(1_024);
    w.some().bytes(MARKER.as_bytes());
    accepted(w.finish())
}

#[test]
fn the_body_is_lent_with_no_copy_and_wiped() {
    let dropped = BODIES_DROPPED.load(Ordering::SeqCst);
    let ((), freed) = watch(MARKER, || {
        // The pool lets go of every autoreleased reference before the count is read.
        autoreleasepool(|_| {
            let task = marked_post();
            let lent = task.body.as_ref().expect("a body").bytes().as_ptr();
            let request = build(task).expect("the request is built");
            assert_eq!(request.HTTPMethod().to_string(), "POST");
            let body = request.HTTPBody().expect("the request has a body");
            // SAFETY: nothing changes the data while the slice is read; it is the test's own.
            let bytes = unsafe { body.as_bytes_unchecked() };
            assert_eq!(bytes, MARKER.as_bytes());
            assert_eq!(
                bytes.as_ptr(),
                lent,
                "the platform reads the payload's own bytes"
            );
            drop(body);
            drop(request);
        });
    });
    assert_eq!(
        BODIES_DROPPED.load(Ordering::SeqCst),
        dropped + 1,
        "the data's deallocator dropped the body"
    );
    assert_eq!(
        freed, 0,
        "the body is wiped when the platform lets go of it"
    );
}

#[test]
fn the_url_read_back_leaves_no_unwiped_copy() {
    let ((), freed) = watch(MARKER, || {
        autoreleasepool(|_| {
            // Built in one buffer of its length, so the test frees no partial copy itself.
            let parts = ["https://api.example.com/", MARKER, "?token=", MARKER];
            let mut url = String::with_capacity(parts.iter().map(|part| part.len()).sum());
            parts.iter().for_each(|part| url.push_str(part));
            let request = build(get_owned(url)).expect("the request is built");
            drop(request);
        });
    });
    assert_eq!(freed, 0, "every Rust copy of the URL is wiped");
}

#[cfg(framebind_lab)]
#[test]
fn the_anchor_names_one_host_and_port() {
    let anchor = crate::lab_anchor::LabAnchor::new("localhost:8443", b"");
    assert!(anchor.names("localhost", 8443));
    assert!(!anchor.names("localhost", 443), "another port");
    assert!(!anchor.names("other.localhost", 8443), "another host");
    assert!(!anchor.names("localhost.", 8443), "a host one byte longer");
    let default_port = crate::lab_anchor::LabAnchor::new("api.example.com", b"");
    assert!(default_port.names("api.example.com", 443));
    for refused in ["", ":8443", "localhost:0", "localhost:65536", "localhost:x"] {
        let anchor = crate::lab_anchor::LabAnchor::new(refused, b"");
        assert!(!anchor.names("localhost", 8443), "{refused:?}");
        assert!(!anchor.names("", 8443), "{refused:?}");
    }
    let address = crate::lab_anchor::LabAnchor::new("127.0.0.1:8443", b"");
    assert!(!address.names("127.0.0.1", 8443), "a name, not an address");
}
