//! The HTTPS plugin's platform half for Apple systems (iPhone, Mac Catalyst and macOS): the
//! requests of `framebind-plugin-https` carried over `NSURLSession`. The twin of the Kotlin
//! class `HttpsPlugin`, on the same channel and wire.
//!
//! An app registers one [`HttpsHalf`] in its `app!` line, beside the Rust half
//! `framebind_plugin_https::Https`, which sends the requests:
//!
//! ```ignore
//! framebind_apple::app!(|| {
//!     use framebind_apple::AppConfig;
//!     use framebind_plugin_https_apple::{DEFAULT_CONCURRENCY, HttpsHalf};
//!     let config = AppConfig::new(root);
//!     // An entry the grammar refuses is the app's own error: no half, and the channel answers
//!     // `Unavailable`.
//!     match HttpsHalf::new(&["api.example.com"], DEFAULT_CONCURRENCY) {
//!         Ok(half) => config.platform_half(half),
//!         Err(_) => config,
//!     }
//! });
//! ```
//!
//! [`HttpsHalf::from_info_plist`] reads the allowed hosts from the bundle's `Info.plist` key
//! [`ALLOWED_HOSTS_INFO_KEY`] instead.
//!
//! Each call reads and checks the request again with `framebind_plugin_https::platform`
//! against the half's own allowed hosts and the framework's caps, before any connection; a call
//! blocks its pool thread until its task ends, so the host's pool, at most the half's
//! concurrency, bounds the tasks in flight. The session is ephemeral, with no cookie store, no
//! URL cache and no credential store; redirects are not followed (the 3xx is the answer); a
//! request is sent once, and an HTTP authentication challenge is answered with its 401 (or a
//! proxy's 407) and no body; server trust is the system's evaluation with its host-name
//! check. The request's deadline is the request's idle
//! bound (`timeoutInterval`), which bounds the connect step too: no event of the platform marks
//! the end of the connect step, so `HttpsConfig::connect_timeout_ms` is not used on Apple.
//!
//! What an Apple app plans for:
//!
//! - **Headers the platform adds** when the request names none: a `User-Agent` with the app's
//!   executable name and CFNetwork's and Darwin's versions, `Accept-Encoding: gzip, deflate, br`
//!   with transparent decoding, `Accept-Language` with the user's languages, `Accept: */*`, and
//!   `Content-Length: 0` on a `POST` or `DELETE` with no body. An app's own `User-Agent` and
//!   `Accept-Encoding` replace the platform's.
//! - **Kept headers.** After the platform decodes a compressed body, `Content-Encoding` and the
//!   compressed `Content-Length` stay in the response's headers, and a header the server sent
//!   twice reads as both values joined by `, `; the joined value is held to the same limits.
//! - **`Authorization`** is on Apple's list of headers the system may change or not send; a
//!   `Bearer` value set by an app arrives over HTTP/1.1, and other cases are not verified.
//! - **A 401.** For a scheme the platform handles (`WWW-Authenticate: Basic`, Digest, NTLM,
//!   Negotiate, and a proxy's 407), any answer to its challenge but a cancel makes the platform
//!   send the request once more, body included (observed on macOS 27.3). The half cancels the
//!   challenge and answers the 401's status and kept headers with an empty body, where Android
//!   delivers the body too. A 401 with a scheme the platform does not handle (`Bearer`) raises
//!   no challenge and comes with its body, as any other response.
//! - **Trust.** The system's default evaluation also accepts a root the user or a device
//!   profile trusts. The plugin sends `https` only; an app adds no App Transport Security
//!   exception such as `NSAllowsArbitraryLoads` for it.
//! - **Sandbox.** A sandboxed Mac app needs the entitlement
//!   `com.apple.security.network.client`; the framework ships no entitlements.
//! - **Process-wide state.** A class registered with `NSURLProtocol` and the shared cookie
//!   store, URL cache and credential store do not reach the half's session. The system's proxy,
//!   VPN and DNS settings apply.
//!
//! Foundation's own copies of the URL, the header values, the response and each received chunk
//! cannot be wiped; the half wipes its own copies and the reply it builds, and lends the body
//! to the platform with no copy, wiping it when the platform lets go. Nothing is logged.
//!
//! Off Apple systems the crate builds and exports nothing; its engine and its tests, with a
//! fake session, run on every host.
#![deny(unsafe_code)]
#![warn(missing_docs)]

// Off Apple systems no half is made outside the tests: the public constructors need the
// platform's session.
#[cfg_attr(
    not(any(test, target_vendor = "apple")),
    expect(dead_code, reason = "off Apple systems only the tests make a half")
)]
mod engine;
#[cfg_attr(
    not(any(test, target_vendor = "apple")),
    expect(dead_code, reason = "off Apple systems only the tests make a half")
)]
mod half;
#[cfg(all(target_vendor = "apple", feature = "lab-anchor"))]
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

#[cfg(target_vendor = "apple")]
pub use half::{ALLOWED_HOSTS_INFO_KEY, DEFAULT_CONCURRENCY, HttpsHalf, MAX_CONCURRENCY};

#[cfg(test)]
mod tests;
