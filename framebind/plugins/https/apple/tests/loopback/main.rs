//! The half over the real `NSURLSession` against a TLS server on this Mac's loopback (design
//! 7.2). Ignored by default; run with
//! `RUSTFLAGS="--cfg framebind_lab" cargo test -p framebind-plugin-https-apple --test loopback -- --ignored`
//! (needs `bun` and `openssl`). Without the flag only the case that needs no test-only trust
//! runs, which shows that a default build trusts no extra certificate.
//!
//! Each test starts its own server with a throwaway certificate in a temporary folder of its
//! own, and runs each call as the host's pool does. No network beyond 127.0.0.1 is used. The
//! server, its script and the cases are `plugins/https/loopback/`, which every half's tests share.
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

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(20);

/// The wire's code of a failed secure connection.
const TLS: i32 = 3;

/// The wire's code of a bound that ran out.
#[cfg(framebind_lab)]
const TIMEOUT: i32 = 2;

/// The body of a 401 whose challenge the platform handles: the half cancels the challenge, which
/// takes the body with it.
#[cfg(framebind_lab)]
const CHALLENGED_BODY: &[u8] = b"";
