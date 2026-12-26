//! Another user of WinHTTP in the process, which keeps its connections, beside the half's writes.
//! Where WinHTTP shares connections between sessions (measured on Windows Server 2019), a write can
//! be given one: the half has to close it before it goes out. Elsewhere every write is answered.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Networking::WinHttp;
use windows::core::{PCWSTR, w};

use super::anchored::trusting;
use super::once::{Counts, ENDS, Over, Watch, arrived, count, send, server, write};

/// A handle, closed when it drops.
struct Handle(*mut c_void);

// SAFETY: a WinHTTP handle belongs to no thread; this value closes it once.
unsafe impl Send for Handle {}
// SAFETY: threads share a session only to make connections from it, as the half's own do.
unsafe impl Sync for Handle {}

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

/// A session with WinHTTP's defaults, in its synchronous form.
fn session() -> Handle {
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
    let versions = WinHttp::WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2.to_ne_bytes();
    // SAFETY: the session is live, and WinHTTP copies the bytes, a `DWORD` as the option is.
    unsafe {
        WinHttp::WinHttpSetOption(
            Some(session.0),
            WinHttp::WINHTTP_OPTION_SECURE_PROTOCOLS,
            Some(&versions),
        )
    }
    .expect("TLS 1.2");
    session
}

/// A `GET` of `path` whose connection stays open after; whether it was answered.
fn get(session: &Handle, port: u16, path: &str) -> bool {
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    // SAFETY: the session is live and the name NUL-terminated.
    let connection =
        Handle::new(unsafe { WinHttp::WinHttpConnect(session.0, w!("localhost"), port, 0) });
    // SAFETY: the connection is live, and the texts are NUL-terminated or null.
    let request = Handle::new(unsafe {
        WinHttp::WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WinHttp::WINHTTP_FLAG_SECURE,
        )
    });
    let mut buffer = [0u8; 1024];
    let mut read = u32::MAX;
    // SAFETY: the request is live and has no headers and no body of the caller's, and the buffer is
    // writable for its length.
    let answered = unsafe {
        WinHttp::WinHttpSendRequest(request.0, None, None, 0, 0, 0).is_ok()
            && WinHttp::WinHttpReceiveResponse(request.0, std::ptr::null_mut()).is_ok()
            && loop {
                let len = buffer.len() as u32;
                let piece = buffer.as_mut_ptr().cast();
                // Read to its end, or the connection is not kept.
                if WinHttp::WinHttpReadData(request.0, piece, len, &raw mut read).is_err() {
                    break false;
                }
                if read == 0 {
                    break true;
                }
            }
    };
    // The request closes before its connection.
    drop(request);
    answered
}

/// A write that did not arrive was given up; one that did was once, and on a connection of its own.
fn check(what: &str, counts: &Counts) {
    println!(
        "{what}: {counts:?}, given up {}",
        counts.writes - counts.arrived
    );
    assert!(counts.twice.is_empty(), "sent twice: {:?}", counts.twice);
    assert_eq!(counts.on_kept, 0, "writes on a kept connection");
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn no_write_goes_out_on_a_connection_of_another_user() {
    let _watch = Watch::over("no_write_goes_out_on_a_connection_of_another_user");
    let server = server();
    let half = trusting(&server);
    let (other, port) = (session(), server.port);
    let mut sent = BTreeMap::new();
    for (before, rounds) in [("/ok", 4), ("/last", 4)] {
        for _ in 0..rounds {
            for (path, bodies) in ENDS {
                for body in bodies {
                    get(&other, port, before);
                    let (target, wire) = write(port, path, *body);
                    let is_answered = send(&half, &target, &wire).is_some();
                    sent.insert(target, is_answered);
                }
            }
        }
    }
    let counts = count(&sent, &arrived(port, &half));
    check("a write after another user's read", &counts);
}

#[test]
#[ignore = "needs a TLS server on this machine's loopback (bun and openssl)"]
fn no_write_goes_out_on_a_connection_of_another_user_that_reads_meanwhile() {
    let _watch =
        Watch::over("no_write_goes_out_on_a_connection_of_another_user_that_reads_meanwhile");
    let server = server();
    let half = trusting(&server);
    let (other, port, is_over) = (session(), server.port, AtomicBool::new(false));
    let mut sent = BTreeMap::new();
    std::thread::scope(|scope| {
        let _over = Over(&is_over);
        for _ in 0..4 {
            scope.spawn(|| {
                while !is_over.load(Ordering::SeqCst) {
                    get(&other, port, "/ok");
                }
            });
        }
        for n in 0..200 {
            let (path, bodies) = ENDS[if n % 2 == 0 { 0 } else { n / 2 % ENDS.len() }];
            let (target, wire) = write(port, path, bodies[n % bodies.len()]);
            let is_answered = send(&half, &target, &wire).is_some();
            sent.insert(target, is_answered);
        }
    });
    let counts = count(&sent, &arrived(port, &half));
    check("writes beside another user's four readers", &counts);
}
