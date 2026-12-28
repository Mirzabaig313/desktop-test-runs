//! The half over the real `NSURLSession`, against a TLS server on this Mac's loopback. Ignored by
//! default. It needs `bun` and `openssl`. Run it with `RUSTFLAGS="--cfg framebind_lab" cargo test
//! -p framebind-plugin-https-apple --test loopback -- --ignored`. Without the flag only the case
//! that needs no test-only trust runs.
//!
//! The server, its script and the cases are in `plugins/https/loopback/`, which every half's tests
//! share.
#![cfg(target_vendor = "apple")]

// Without the test-only trust only the untrusted case runs, which needs no reply.
#[cfg_attr(
    not(framebind_lab),
    expect(dead_code, reason = "without the flag no case reads a reply")
)]
#[path = "../../../loopback/call.rs"]
mod call;
#[cfg_attr(
    not(framebind_lab),
    expect(dead_code, reason = "without the flag no case trusts the certificate")
)]
#[path = "../../../loopback/server.rs"]
mod server;
#[path = "../../../loopback/untrusted.rs"]
mod untrusted;
#[expect(dead_code, reason = "the desktop half's own cases use the rest of it")]
#[path = "../../../loopback/wire.rs"]
mod wire;

#[cfg(framebind_lab)]
#[path = "../../../loopback/anchored.rs"]
mod anchored;

use std::time::Duration;

use framebind_plugin_https_apple::{DEFAULT_CONCURRENCY, HttpsHalf};

/// Only stops a hung test.
const LONG: Duration = Duration::from_secs(20);

const TLS: i32 = 3;

#[cfg(framebind_lab)]
const TIMEOUT: i32 = 2;

/// The body of a 401 whose challenge the platform handles: the half cancels the challenge, which
/// takes the body with it.
#[cfg(framebind_lab)]
const CHALLENGED_BODY: &[u8] = b"";
