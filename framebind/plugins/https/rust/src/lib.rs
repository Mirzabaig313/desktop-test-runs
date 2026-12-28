#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]
//! An HTTPS client for Framebind apps, over the platform's own HTTPS stack. This crate is the
//! plugin's Rust half. A platform half (on Android the Kotlin class `HttpsPlugin`) answers on the
//! same channel.
//!
//! Make one [`Https`] from an [`HttpsConfig`] on the UI thread. It names the hosts the app allows
//! and the limits it sets, and a bad configuration is a [`ConfigError`]. Then call [`Https::send`]
//! from a worker thread with a [`Request`] and a
//! [`CancelToken`](framebind_core::plugin::CancelToken), which a session cancels on sign-out or
//! lock.
//!
//! Before any I/O the request is checked against the configuration: the URL's form, its host and
//! port, its path, the headers, the kept header names, the body and the deadline. A refused request
//! is a [`RequestError`], and nothing of it is sent. A [`Response`] carries any status, the headers
//! the request asked to keep, and the body. Every way a request gets no complete answer is an
//! [`HttpsError`].
//!
//! ```no_run
//! use std::thread;
//!
//! use framebind_core::plugin::CancelToken;
//! use framebind_plugin_https::{ConfigError, Https, HttpsConfig, HttpsError, Method, Request};
//! use zeroize::Zeroizing;
//!
//! // On the UI thread, inside the runtime: one client for the app, one token per session.
//! let https = Https::new(HttpsConfig {
//!     allowed_hosts: vec!["api.example.com".to_owned()],
//!     ..HttpsConfig::default()
//! })?;
//! let session = CancelToken::new();
//!
//! // On a worker thread: the call parks it until the reply, the deadline or a cancel.
//! let token = session.clone();
//! let _worker = thread::spawn(move || -> Result<(), HttpsError> {
//!     let url = Zeroizing::new("https://api.example.com/v1/items".to_owned());
//!     let request = Request::new(Method::Get, url)
//!         .header("Accept", Zeroizing::new("application/json".to_owned()))
//!         .keep_header("ETag");
//!     let response = https.send(request, &token)?;
//!     let _status: u16 = response.status();
//!     let _etag: Option<&str> = response.header("ETag");
//!     let _body: &[u8] = response.body();
//!     Ok(())
//! });
//!
//! // Later, on sign-out or lock, from any thread: a call still waiting ends with
//! // `HttpsError::Cancelled`. It sits here only to show the call.
//! session.cancel();
//! # Ok::<(), ConfigError>(())
//! ```
//!
//! # What the platform adds on Android
//!
//! The platform's stack adds headers and reads settings of the whole process:
//!
//! - With no `User-Agent` in the request it sends one with the device's model and build. Set your
//!   own if that matters.
//! - With no `Accept-Encoding` it asks for gzip and decompresses the body, which hides
//!   `Content-Encoding` and `Content-Length` from the kept headers.
//! - On a `POST`, `PUT`, `PATCH` or `DELETE` with no body it sends `Content-Length: 0` and, unless
//!   the request names one, `Content-Type: application/x-www-form-urlencoded`.
//! - The device's proxy settings apply. TLS stays end to end to the host.
//! - The process-wide TLS defaults (`HttpsURLConnection.setDefaultSSLSocketFactory`,
//!   `setDefaultHostnameVerifier`) decide the plugin's trust, and an installed
//!   `java.net.Authenticator` can answer a 401 with a second request that carries an
//!   `Authorization` header. Any code in the process can set them, a third-party SDK included. The
//!   plugin does not detect them, so an app must keep all three unset.
//!
//! The docs of the Apple and desktop halves say what their platforms add. The [`platform`] module
//! is for a platform half written in Rust. An app does not use it.

mod client;
mod config;
mod error;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzz_entry;
mod image;
mod limits;
pub mod platform;
mod request;
mod response;
mod wire;

pub use config::HttpsConfig;
pub use error::{ConfigError, HttpsError, RequestError};
pub use image::image_loader;
pub use limits::{
    DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_DEADLINE_MS, MAX_ALLOWED_HOSTS, MAX_BODY_BYTES,
    MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS, MAX_HEADER_BYTES, MAX_HEADERS, MAX_KEPT_HEADERS,
    MAX_KEPT_NAME_BYTES, MAX_KEPT_VALUE_BYTES, MAX_MESSAGE_BYTES, MAX_URL_BYTES,
};
pub use request::{Method, Request};
pub use response::Response;

use std::fmt;
use std::sync::Arc;

use framebind_core::plugin::{BlockingChannel, Channel};

use config::CheckedConfig;

/// The plugin's channel, `framebind.https`, which is sensitive. A platform half declares the same
/// name, `sensitive` flag and message limit.
pub const CHANNEL: Channel = Channel::secret("framebind.https").max_message(MAX_MESSAGE_BYTES);

/// The HTTPS client. Clones share the configuration and reach the same plugin.
#[derive(Clone)]
pub struct Https {
    channel: BlockingChannel,
    config: Arc<CheckedConfig>,
}

impl Https {
    /// Checks `config` and creates the client. Call it on the UI thread.
    ///
    /// # Errors
    ///
    /// The [`ConfigError`] of the first part of `config` that is refused: the host list, then each
    /// limit.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter), whatever the configuration
    /// holds.
    pub fn new(config: HttpsConfig) -> Result<Https, ConfigError> {
        let channel = CHANNEL.blocking();
        let config = config::check(config)?;
        Ok(Https {
            channel,
            config: Arc::new(config),
        })
    }
}

/// Never shows a host, a port or a limit.
impl fmt::Debug for Https {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Https")
            .field("channel", &CHANNEL.name())
            .field("hosts", &self.config.hosts.len())
            .finish()
    }
}

#[cfg(test)]
mod tests;
