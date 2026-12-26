//! The half beside a direct call of the client under it, in one program: libcurl's easy interface on
//! Linux, WinHTTP on Windows. A measurement, ignored by default, that needs `bun` and `openssl`:
//!
//! ```sh
//! RUSTFLAGS="--cfg framebind_lab" cargo test --release -p framebind-plugin-https-desktop --test direct \
//!     -- --ignored --nocapture --test-threads=1 requests
//! ```
//!
//! Both sides ask the loopback server for the same bodies in turns, each request on a thread of its
//! own. A side's time runs from before that thread starts to the answer in the caller's hand; making
//! and closing the client counts where every request makes a connection. The answers are compared
//! outside the time. Peak memory is read in a process of its own for each run of a side.
//!
//! On Windows only the kept connection runs: WinHTTP can share connections between all its users in
//! a process, so a new half does not mean a new connection there. The server's certificate goes
//! among the trusted roots, as `loopback/trust.rs` says.
//!
//! `FRAMEBIND_DIRECT_AS_IN_AN_APP=1` gives both sides an app's allocator (`memory.rs`), and with
//! `MALLOC_MMAP_THRESHOLD_=1048576` they have an app's memory on Linux.
//!
//! `gallery_start` is the desktop gallery's start with and without the half (`start.rs`), and
//! `load` what making the half costs beside loading libcurl by hand.
#![cfg(all(framebind_lab, any(target_os = "linux", target_os = "windows")))]

#[path = "../../../loopback/call.rs"]
#[expect(dead_code, reason = "a measurement cancels nothing")]
mod call;
#[cfg_attr(target_os = "linux", path = "curl.rs")]
#[cfg_attr(target_os = "windows", path = "winhttp.rs")]
mod client;
mod memory;
mod numbers;
mod process;
mod requests;
#[path = "../../../loopback/server.rs"]
#[allow(dead_code, reason = "each system uses its own part of it")]
mod server;
#[cfg(target_os = "linux")]
mod start;
#[cfg(target_os = "windows")]
#[path = "../../../loopback/trust.rs"]
mod trust;
#[path = "../../../loopback/wire.rs"]
#[expect(dead_code, reason = "a measurement sends a GET alone")]
mod wire;

use std::time::Duration;

use framebind_plugin_https_desktop::HttpsHalf;

/// A hang guard only: every wait ends by the event it waits for.
const LONG: Duration = Duration::from_secs(20);

/// What one request answered, on either side.
struct Answer {
    status: u32,
    /// The value of each of [`KEPT`].
    kept: Vec<Option<String>>,
    body: Vec<u8>,
}

/// The headers both sides keep. The HTTP/1.1 server sends the first with a body, the HTTP/2 server
/// the second, and neither the third.
const KEPT: [&str; 3] = ["Content-Length", "X-Kept", "X-Absent"];
