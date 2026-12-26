//! The HTTPS plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, with its
//! allowed hosts and its engine.

use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};
use framebind_plugin_https::platform::{AllowedHosts, check_concurrency};
use framebind_plugin_https::{CHANNEL, ConfigError};

use crate::engine::{Engine, KeyLogCheck, Stack};

/// The environment variable that makes a TLS library write its keys to a file. Windows' own TLS
/// does not read it.
#[cfg(not(target_os = "windows"))]
const KEY_LOG_VARIABLE: &str = "SSLKEYLOGFILE";

/// The HTTPS plugin's platform half for desktop systems: on Linux over the system's libcurl, on
/// Windows over WinHTTP; the twin of the Kotlin class `HttpsPlugin`. An app registers it in its
/// `app!` line with `AppConfig::platform_half`, beside the Rust half
/// `framebind_plugin_https::Https`, which sends the requests.
///
/// Its channel is `framebind_plugin_https::CHANNEL` itself, so its name, its flag and its limit
/// cannot drift from the Rust half's. Each call reads and checks the request again against the
/// half's own allowed hosts and the framework's caps before any I/O, and is answered once: with
/// the reply, or with one of the wire's error codes. `Debug` shows the concurrency and the count
/// of running calls, never a host.
///
/// On any other system the half has no HTTPS client, and every call is answered as with no half.
pub struct HttpsHalf {
    hosts: AllowedHosts,
    concurrency: usize,
    engine: Engine,
}

impl HttpsHalf {
    /// A half that allows `allowed_hosts` and runs `concurrency` calls at once; the twin of
    /// `HttpsPlugin(allowedHosts, concurrency)`. Each entry is `host` or `host:port` in the
    /// grammar of `framebind_plugin_https::HttpsConfig::allowed_hosts`.
    ///
    /// On Windows this opens nothing: the first request does.
    ///
    /// On Linux, call it in the app's `app!` closure, before the app starts a thread. The first
    /// call in the process loads the system's libcurl and initialises it, and a libcurl before
    /// 7.84.0 can only be initialised while the process has one thread: with more, the half does
    /// not use it.
    ///
    /// What the load finds holds for the life of the process. When there is no usable libcurl
    /// (none installed, one older than 7.54.0, or one that did not initialise), every call is
    /// answered as with no half (`HttpsError::Unavailable`). When the environment variable
    /// `SSLKEYLOGFILE` is set, libcurl is not loaded and every call is answered code 7
    /// (`HttpsError::PlatformStores`), since a TLS library then writes its keys to that file.
    ///
    /// # Errors
    ///
    /// `ConfigError::NoHost` for no entry, `ConfigError::TooManyHosts` for more than
    /// `MAX_ALLOWED_HOSTS`, `ConfigError::BadHost` for an entry outside the grammar or a host and
    /// port named twice, and `ConfigError::Concurrency` for a concurrency outside 1 to
    /// [`MAX_CONCURRENCY`](crate::MAX_CONCURRENCY); the hosts are checked first, and nothing is
    /// loaded then. An app registers no half then, and the channel answers `Unavailable`.
    pub fn new(allowed_hosts: &[&str], concurrency: usize) -> Result<HttpsHalf, ConfigError> {
        HttpsHalf::with_stack(
            allowed_hosts,
            concurrency,
            platform_stack,
            Box::new(key_log_is_set),
        )
    }

    /// A half that allows `hosts` and runs `concurrency` calls at once over the client that
    /// `load` finds, given the concurrency. `key_log_is_set` is asked before each call's I/O.
    pub(crate) fn with_stack(
        hosts: &[&str],
        concurrency: usize,
        load: impl FnOnce(usize) -> Stack,
        key_log_is_set: KeyLogCheck,
    ) -> Result<HttpsHalf, ConfigError> {
        let hosts = AllowedHosts::new(hosts)?;
        check_concurrency(concurrency)?;
        Ok(HttpsHalf {
            hosts,
            concurrency,
            engine: Engine::new(load(concurrency), key_log_is_set),
        })
    }

    /// This half, trusting `der` (one DER certificate) as the only root for the server at
    /// `host_port` (`host` or `host:port`, port 443 when none is named), with the host-name check
    /// kept; every other server gets the system's trust. For a measure build and the loopback
    /// tests only: it exists only in a build made with `RUSTFLAGS="--cfg framebind_lab"`, which no
    /// crate can turn on and no store build sets. The system's trust store is never changed.
    ///
    /// Requests to that server fail with code 3 when the certificate cannot be read, and with
    /// code 4 on a libcurl that takes no certificate from memory (before 7.77.0, or built with
    /// GnuTLS). A `host_port` that names no host and port is never used.
    ///
    /// On Windows this changes nothing, and the server needs a certificate the system trusts:
    /// WinHTTP takes another root only with its own check of the certificate turned off.
    ///
    /// For Framebind's own lab, [outside the version promise](framebind_core#what-is-promised).
    #[cfg(framebind_lab)]
    pub fn with_lab_anchor(self, host_port: &str, der: &'static [u8]) -> HttpsHalf {
        let anchor = crate::lab_anchor::LabAnchor::new(host_port, der);
        #[cfg(target_os = "linux")]
        let half = HttpsHalf {
            engine: Engine::new(
                crate::curl::stack(self.concurrency, anchor),
                Box::new(key_log_is_set),
            ),
            ..self
        };
        #[cfg(not(target_os = "linux"))]
        let half = {
            drop(anchor);
            self
        };
        half
    }
}

/// The system's libcurl.
#[cfg(target_os = "linux")]
fn platform_stack(concurrency: usize) -> Stack {
    crate::curl::stack(concurrency, None)
}

/// WinHTTP.
#[cfg(target_os = "windows")]
fn platform_stack(_concurrency: usize) -> Stack {
    crate::winhttp::stack()
}

/// No client: this crate has one for Linux and one for Windows.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn platform_stack(_concurrency: usize) -> Stack {
    Stack::Missing
}

/// Never: Windows' own TLS writes its keys for no environment variable, so one set for another
/// program refuses nothing here.
#[cfg(target_os = "windows")]
pub(crate) fn key_log_is_set() -> bool {
    false
}

/// Whether the process is told to write its TLS keys, an empty value included.
#[cfg(not(target_os = "windows"))]
pub(crate) fn key_log_is_set() -> bool {
    std::env::var_os(KEY_LOG_VARIABLE).is_some()
}

impl PlatformHalf for HttpsHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn concurrency(&self) -> usize {
        self.concurrency
    }

    fn call(&self, call: HalfCall) {
        self.engine.call(&self.hosts, call);
    }

    fn cancel(&self, id: u64) {
        self.engine.cancel(id);
    }

    fn close(&self) {
        self.engine.close();
    }
}

impl fmt::Debug for HttpsHalf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpsHalf")
            .field("concurrency", &self.concurrency)
            .field("engine", &self.engine)
            .finish_non_exhaustive()
    }
}
