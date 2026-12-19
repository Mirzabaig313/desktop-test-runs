//! The half over the real `NSURLSession` against a TLS server on this Mac's loopback (design
//! 7.2). Ignored by default; run with
//! `cargo test -p framebind-plugin-https-apple --features lab-anchor --test loopback -- --ignored`
//! (needs `bun` and `openssl`). Without the feature only the case that needs no test-only trust
//! runs, which shows that a default build trusts no extra certificate.
//!
//! Each test starts its own server with a throwaway certificate in a temporary folder of its
//! own, and runs each call as the host's pool does. No network beyond 127.0.0.1 is used.
#![cfg(target_vendor = "apple")]

// Without the test-only trust only the untrusted case runs, which needs no reply.
#[cfg_attr(
    not(feature = "lab-anchor"),
    expect(dead_code, reason = "without the feature no case reads a reply")
)]
mod call;
#[cfg_attr(
    not(feature = "lab-anchor"),
    expect(
        dead_code,
        reason = "without the feature no case trusts the certificate"
    )
)]
mod server;
#[cfg_attr(
    not(feature = "lab-anchor"),
    expect(
        dead_code,
        reason = "without the feature no case sends a body or reads a reply"
    )
)]
mod wire;

#[cfg(feature = "lab-anchor")]
mod anchored;

use std::sync::Arc;
use std::time::Duration;

use framebind_core::plugin::PlatformHalf;
use framebind_plugin_https_apple::{DEFAULT_CONCURRENCY, HttpsHalf};

use call::Running;
use server::Server;
use wire::Wire;

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(20);

/// The wire's code of a failed secure connection.
const TLS: i32 = 3;

#[test]
#[ignore = "needs a TLS server on this Mac's loopback (bun and openssl)"]
fn a_self_signed_server_without_the_anchor_answers_tls() {
    let server = Server::start();
    let half = HttpsHalf::new(&[&server.host_port()], DEFAULT_CONCURRENCY)
        .expect("the server's entry passes the grammar");
    let half = Arc::new(half);
    let call = Running::send(&half, 1, &Wire::get(server.port, "/hello"));
    assert_eq!(call.code(), TLS);
    half.close();
}
