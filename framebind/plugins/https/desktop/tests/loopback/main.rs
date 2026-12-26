//! The half over the system's libcurl or WinHTTP against a TLS server on this machine's loopback.
//! Ignored by default; run on Linux with
//! `RUSTFLAGS="--cfg framebind_lab" cargo test -p framebind-plugin-https-desktop --test loopback -- --ignored`
//! (needs `bun` and `openssl`). Without the flag only the cases that need no test-only trust
//! run, which show that a default build trusts no extra certificate.
//!
//! Each test starts its own server with a throwaway certificate in a temporary folder of its
//! own, and runs each call as the host's pool does. No network beyond the loopback is used. The
//! server, its script and the cases every half shares are `plugins/https/loopback/`.
//!
//! On Windows the same command with `--test-threads=1` after `--ignored`, since each case puts its
//! server's certificate among the trusted roots and takes it away again: `loopback/trust.rs` says
//! where, and what to set on a machine with nobody at it.
#![cfg(any(target_os = "linux", target_os = "windows"))]

// Without the test-only trust only the cases with no reply run.
#[cfg_attr(
    not(framebind_lab),
    expect(dead_code, reason = "without the flag no case reads a reply")
)]
#[path = "../../../loopback/call.rs"]
mod call;
#[cfg(framebind_lab)]
mod cut;
#[cfg(target_os = "linux")]
mod environment;
#[cfg_attr(
    not(framebind_lab),
    expect(dead_code, reason = "without the flag no case trusts the certificate")
)]
#[path = "../../../loopback/server.rs"]
mod server;
#[cfg_attr(
    not(framebind_lab),
    expect(
        dead_code,
        reason = "without the flag no case sends a body or reads a reply"
    )
)]
#[path = "../../../loopback/wire.rs"]
mod wire;

#[path = "../../../loopback/untrusted.rs"]
mod untrusted;

#[cfg(framebind_lab)]
#[path = "../../../loopback/anchored.rs"]
mod anchored;
#[cfg(all(framebind_lab, target_os = "windows"))]
mod given_up;
#[cfg(all(framebind_lab, target_os = "linux"))]
mod http2;
#[cfg(framebind_lab)]
mod once;
#[cfg(all(framebind_lab, target_os = "windows"))]
mod other_user;
#[cfg(all(framebind_lab, target_os = "linux"))]
mod sent;
#[cfg(target_os = "windows")]
#[path = "../../../loopback/trust.rs"]
mod trust;
#[cfg(all(framebind_lab, target_os = "windows"))]
mod windows;

#[cfg(target_os = "linux")]
use std::net::TcpListener;
#[cfg(target_os = "linux")]
use std::sync::Arc;
use std::time::Duration;
#[cfg(target_os = "linux")]
use std::time::Instant;

use framebind_plugin_https_desktop::{DEFAULT_CONCURRENCY, HttpsHalf};

#[cfg(target_os = "linux")]
use call::Running;
#[cfg(target_os = "linux")]
use wire::Wire;

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(20);

#[cfg(any(target_os = "linux", framebind_lab))]
const CONNECT: i32 = 1;
#[cfg(any(target_os = "linux", framebind_lab))]
const TIMEOUT: i32 = 2;
/// The wire's code of a failed secure connection.
const TLS: i32 = 3;

/// The body of a 401 with a challenge: neither client answers one, so it comes whole.
#[cfg(framebind_lab)]
const CHALLENGED_BODY: &[u8] = b"denied";

#[cfg(target_os = "linux")]
#[test]
#[ignore = "uses this machine's loopback"]
fn the_connect_bound_ends_a_handshake_that_stalls() {
    // It takes the connection and never answers the handshake.
    let silent = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = silent.local_addr().expect("bound").port();
    let half = HttpsHalf::new(&[&format!("localhost:{port}")], 1).expect("an entry");
    let half = Arc::new(half);
    let wire = Wire::get(port, "/")
        .connect_timeout_ms(500)
        .deadline_ms(60_000);
    let start = Instant::now();
    assert_eq!(Running::send(&half, 1, &wire).code(), TIMEOUT);
    assert!(
        start.elapsed() < LONG,
        "the connect bound, not the deadline"
    );
    drop(silent);
    // Nobody listens now.
    assert_eq!(Running::send(&half, 2, &wire).code(), CONNECT);
}
