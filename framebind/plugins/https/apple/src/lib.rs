//! The HTTPS plugin's platform half for iPhone, Mac Catalyst and macOS. It carries the requests of
//! `framebind-plugin-https` over `NSURLSession`.
//!
//! Register one [`HttpsHalf`] in the `app!` line, beside the Rust half
//! `framebind_plugin_https::Https`, which sends the requests:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_https_apple::{DEFAULT_CONCURRENCY, HttpsHalf};
//!     // The hosts are constants, so `expect` stops a misspelt one at the first start.
//!     let https = HttpsHalf::new(&["api.example.com"], DEFAULT_CONCURRENCY)
//!         .expect("each host is a name, or a name and a port");
//!     AppConfig::new(root).platform_half(https)
//! });
//! ```
//!
//! [`HttpsHalf::from_info_plist`] reads the allowed hosts from the bundle's `Info.plist` key
//! [`ALLOWED_HOSTS_INFO_KEY`] instead.
//!
//! The half checks each request again, against its own allowed hosts and the framework's caps,
//! before any connection. The session is ephemeral, with no cookie store, URL cache or credential
//! store. Redirects are not followed: the 3xx is the answer. A request is sent once. Server trust
//! is the system's evaluation with its host-name check.
//!
//! The request's deadline is the platform's idle bound (`timeoutInterval`), which starts again
//! whenever data arrives. It bounds the connect step too, so `HttpsConfig::connect_timeout_ms` is
//! not used on Apple systems.
//!
//! What an Apple app has to know:
//!
//! - **Headers the platform adds** when the request names none: a `User-Agent` with the app's
//!   executable name and CFNetwork's and Darwin's versions, `Accept-Encoding: gzip, deflate, br`
//!   with transparent decoding, `Accept-Language` with the user's languages, `Accept: */*`, and
//!   `Content-Length: 0` on a `POST` or `DELETE` with no body. An app's own `User-Agent` and
//!   `Accept-Encoding` replace the platform's.
//! - **Kept headers.** After the platform decodes a compressed body, `Content-Encoding` and the
//!   compressed `Content-Length` stay in the response's headers. A header the server sent twice
//!   reads as both values joined by `, `, and the joined value is held to the same limits.
//! - **`Authorization`** is on Apple's list of headers the system may change or not send. A
//!   `Bearer` value set by an app arrives over HTTP/1.1. Other cases are not verified.
//! - **A 401.** For a scheme the platform handles (Basic, Digest, NTLM, Negotiate, and a proxy's
//!   407), any answer to its challenge but a cancel makes the platform send the request once more,
//!   body included. The half cancels the challenge and answers the 401's status and kept headers
//!   with an empty body, where Android delivers the body too. A 401 with another scheme (`Bearer`)
//!   comes with its body.
//! - **Trust.** The system's evaluation also accepts a root the user or a device profile trusts.
//!   The plugin sends `https` only, so it needs no App Transport Security exception.
//! - **Sandbox.** A sandboxed Mac app needs the entitlement `com.apple.security.network.client`,
//!   which Framebind does not set.
//! - **Process-wide state.** A class registered with `NSURLProtocol` and the shared cookie store,
//!   URL cache and credential store do not reach the half's session. The system's proxy, VPN and
//!   DNS settings apply.
//!
//! The half wipes its own copies of a request and the reply it builds. It lends the body to the
//! platform with no copy and wipes it when the platform releases it. Foundation's own copies of the
//! URL, the header values, the response and each received chunk cannot be wiped. Nothing is logged.
//!
//! On other systems the crate builds with the same names, and its half answers every call as with
//! no half (`PluginError::Missing`).
#![deny(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]

#[cfg_attr(
    not(any(test, target_vendor = "apple")),
    expect(
        dead_code,
        reason = "off Apple systems only the tests have a session, which reports a task's events"
    )
)]
mod engine;
mod half;
#[cfg(all(target_vendor = "apple", framebind_lab))]
#[expect(
    unsafe_code,
    reason = "the test-only trust calls the Security framework and sends `serverTrust` and `credentialForTrust:`; with the session, the crate's only unsafe code"
)]
mod lab_anchor;
#[cfg(target_vendor = "apple")]
#[expect(
    unsafe_code,
    reason = "the NSURLSession session: its delegate class, the body lent to `NSData` and the walk over a received chunk; with the test-only trust, the crate's only unsafe code"
)]
mod session;

pub use framebind_plugin_https::platform::{DEFAULT_CONCURRENCY, MAX_CONCURRENCY};
pub use half::{ALLOWED_HOSTS_INFO_KEY, HttpsHalf};

#[cfg(test)]
mod tests;
