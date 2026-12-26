#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![warn(missing_debug_implementations)]
//! The HTTPS plugin: an app sends a request from a worker thread with a cancel token and gets
//! back a status, the response headers it asked for and a body, over the platform's own HTTPS
//! stack. This is the Rust half of the plugin; a platform half (on Android the Kotlin class
//! `HttpsPlugin`) is on the same channel.
//!
//! An app makes one [`Https`] from an [`HttpsConfig`] on the UI thread, inside the runtime:
//! [`Https::new`] checks the hosts the app allows and the limits it sets against the
//! framework's caps, the constants at the crate root, and refuses a bad configuration with a
//! [`ConfigError`].
//!
//! A [`Request`] carries a [`Method`], a full `https://` URL, headers, the response headers to
//! keep, an optional body and an optional deadline. Before any I/O it passes strict checks
//! against the configuration: the URL's form, its host and port against the allowed list, its
//! path (with no `.` or `..` segment, see [`RequestError::Path`]), the headers, the kept names,
//! the body and the deadline; a refused request is a [`RequestError`] and nothing of it is
//! encoded.
//!
//! A [`Response`] carries any status, the kept headers and the body. The platform half's reply
//! is hostile input: it is read strictly, and a reply that does not decode is refused whole and
//! wiped. Every way a request gets no complete answer is one [`HttpsError`].
//!
//! [`Https::send`] is the one call that sends: from any thread but the UI thread, with a
//! [`CancelToken`](framebind_core::plugin::CancelToken) that a session cancels on sign-out or
//! lock. It checks the request, sends it and returns the [`Response`] or the error.
//!
//! The [`platform`] module is the other side of the channel, for a platform half written in
//! Rust: the request reader, its check, the reply writer and the error codes. An app does not
//! use it.
//!
//! The platform half sends the request over the platform's stack, which adds to it and reads
//! settings of the whole process. On Android the platform adds a `User-Agent` with the device's
//! model and build when the request names none, so an app that cares sets its own; it adds
//! `Accept-Encoding: gzip` when the request names none and decompresses the body, which hides
//! `Content-Encoding` and `Content-Length` from the kept headers; and on a `POST`, `PUT`, `PATCH`
//! or `DELETE` with no body it sends `Content-Length: 0` and, unless the request names one,
//! `Content-Type: application/x-www-form-urlencoded`. The device's proxy settings apply, and TLS
//! stays end to end to the host. The platform copies its process-wide TLS defaults
//! (`HttpsURLConnection.setDefaultSSLSocketFactory`, `setDefaultHostnameVerifier`) into each
//! connection, so they decide the plugin's trust, and an installed process-wide
//! `java.net.Authenticator` can answer a 401 with a second request that carries an
//! `Authorization` header. An app keeps all three unset (any code in its process can set them, a
//! third-party SDK included); the plugin does not detect them.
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

/// The plugin's channel: `framebind.https`, sensitive, with `MAX_MESSAGE_BYTES` as its limit;
/// every platform half declares the same three (on Android `HttpsPlugin`).
pub const CHANNEL: Channel = Channel::secret("framebind.https").max_message(MAX_MESSAGE_BYTES);

/// The client: a blocking channel to the plugin and the checked configuration.
///
/// `Clone`, `Send` and `Sync`: a clone shares the configuration and reaches the same plugin.
#[derive(Clone)]
pub struct Https {
    channel: BlockingChannel,
    config: Arc<CheckedConfig>,
}

impl Https {
    /// UI thread, inside the runtime: checks the configuration and makes the blocking channel.
    ///
    /// The channel is made first, so a call outside the runtime panics whatever the
    /// configuration holds.
    ///
    /// # Errors
    ///
    /// The [`ConfigError`] of the first part of `config` that is refused: the host list (empty,
    /// over `MAX_ALLOWED_HOSTS`, or with a bad or repeated entry), then each limit.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](framebind_core::Runtime::enter).
    pub fn new(config: HttpsConfig) -> Result<Https, ConfigError> {
        let channel = CHANNEL.blocking();
        let config = config::check(config)?;
        Ok(Https {
            channel,
            config: Arc::new(config),
        })
    }
}

/// The channel's name and the number of allowed hosts; never a host, a port or a limit.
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
