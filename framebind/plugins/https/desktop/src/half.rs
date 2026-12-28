use std::fmt;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};
use framebind_plugin_https::platform::{AllowedHosts, check_concurrency};
use framebind_plugin_https::{CHANNEL, ConfigError};

use crate::engine::{Engine, KeyLogCheck, Stack};

/// Makes a TLS library write its keys to a file. Windows' own TLS does not read it.
#[cfg(not(target_os = "windows"))]
const KEY_LOG_VARIABLE: &str = "SSLKEYLOGFILE";

/// The HTTPS plugin's platform half for desktop systems, over the system's libcurl on Linux and
/// WinHTTP on Windows. An app registers it in its `app!` line with `AppConfig::platform_half`,
/// beside the Rust half `framebind_plugin_https::Https`, which sends the requests.
///
/// Each call checks the request again, against the half's own allowed hosts and the framework's
/// caps, before any I/O. `Debug` shows the concurrency and the count of running calls, never a
/// host.
///
/// On other systems every call is answered as with no half (`PluginError::Missing`).
pub struct HttpsHalf {
    hosts: AllowedHosts,
    concurrency: usize,
    engine: Engine,
}

impl HttpsHalf {
    /// Creates a half that allows `allowed_hosts` and runs `concurrency` calls at once. Each entry
    /// is `host` or `host:port` in the grammar of
    /// `framebind_plugin_https::HttpsConfig::allowed_hosts`.
    ///
    /// On Linux, call it in the app's `app!` closure, before the app starts a thread. The first
    /// call in the process loads and initialises the system's libcurl. A libcurl before 7.84.0 can
    /// only be initialised while the process has one thread, and is not used otherwise. On Windows
    /// this opens nothing.
    ///
    /// What the load finds holds for the life of the process. With no usable libcurl (none
    /// installed, one older than 7.54.0, or one that did not initialise) every call is answered as
    /// with no half (`HttpsError::Unavailable`). When the environment variable `SSLKEYLOGFILE` is
    /// set, a TLS library would write its keys to that file, so libcurl is not loaded and every
    /// call is answered `HttpsError::PlatformStores`.
    ///
    /// # Errors
    ///
    /// `ConfigError::NoHost` for no entry, `ConfigError::TooManyHosts` for more than
    /// `MAX_ALLOWED_HOSTS`, `ConfigError::BadHost` for an entry outside the grammar or named twice,
    /// and `ConfigError::Concurrency` for a concurrency outside 1 to
    /// [`MAX_CONCURRENCY`](crate::MAX_CONCURRENCY). The hosts are checked first, and nothing is
    /// loaded after an error.
    pub fn new(allowed_hosts: &[&str], concurrency: usize) -> Result<HttpsHalf, ConfigError> {
        HttpsHalf::with_stack(
            allowed_hosts,
            concurrency,
            platform_stack,
            Box::new(key_log_is_set),
        )
    }

    /// `load` finds the client, given the concurrency. `key_log_is_set` is asked before each call's
    /// I/O.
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

    /// Trusts `der`, one DER certificate, as the only root for the server at `host_port` (`host` or
    /// `host:port`, port 443 when none is named). The host-name check stays, and every other server
    /// gets the system's trust. The system's trust store is never changed.
    ///
    /// It exists only in a build made with `RUSTFLAGS="--cfg framebind_lab"`, which no crate can
    /// turn on.
    ///
    /// Requests to that server fail with code 3 when the certificate cannot be read, and with code
    /// 4 on a libcurl that takes no certificate from memory (before 7.77.0, or built with GnuTLS).
    /// A malformed `host_port` is never used.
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

#[cfg(target_os = "linux")]
fn platform_stack(concurrency: usize) -> Stack {
    crate::curl::stack(concurrency, None)
}

#[cfg(target_os = "windows")]
fn platform_stack(_concurrency: usize) -> Stack {
    crate::winhttp::stack()
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn platform_stack(_concurrency: usize) -> Stack {
    Stack::Missing
}

/// Always false: Windows' own TLS reads no such variable, so one set for another program must not
/// refuse calls.
#[cfg(target_os = "windows")]
pub(crate) fn key_log_is_set() -> bool {
    false
}

/// True for an empty value too.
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
