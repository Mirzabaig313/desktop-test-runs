use std::fmt;
use std::sync::OnceLock;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};
use framebind_plugin_https::platform::{AllowedHosts, check_concurrency};
use framebind_plugin_https::{CHANNEL, ConfigError};

use crate::engine::{Engine, SessionOpener};
#[cfg(target_vendor = "apple")]
use crate::session::info_plist_hosts;

/// The key of the app bundle's `Info.plist` whose string value lists the allowed hosts, separated
/// by `,` with no spaces (`api.example.com,api.example.com:8443`).
pub const ALLOWED_HOSTS_INFO_KEY: &str = "dev.framebind.plugin.https.ALLOWED_HOSTS";

/// Reads the value of [`ALLOWED_HOSTS_INFO_KEY`]. `None` when the bundle has no such key or its
/// value is not a string.
pub(crate) type HostsReader = Box<dyn Fn() -> Option<String> + Send + Sync>;

pub(crate) enum HostSource {
    Given(AllowedHosts),
    /// The bundle's value, read at the first call. With no value, or one the grammar refuses, every
    /// call is refused.
    Read(HostsReader),
}

/// The HTTPS plugin's platform half on Apple systems, over `NSURLSession`. An app registers it in
/// its `app!` line with `AppConfig::platform_half`, beside the Rust half
/// `framebind_plugin_https::Https`, which sends the requests.
///
/// Each call checks the request again, against the half's own allowed hosts and the framework's
/// caps, before any connection. The half makes its session at the first call that passes the
/// checks. The host's close cancels every task. `Debug` shows the concurrency and the count of
/// running calls, never a host.
///
/// On other systems every call is answered as with no half (`PluginError::Missing`).
pub struct HttpsHalf {
    source: HostSource,
    read: OnceLock<Option<AllowedHosts>>,
    concurrency: usize,
    engine: Engine,
}

impl HttpsHalf {
    /// Creates a half that allows `allowed_hosts` and runs `concurrency` calls at once. Each entry
    /// is `host` or `host:port` in the grammar of
    /// `framebind_plugin_https::HttpsConfig::allowed_hosts`.
    ///
    /// # Errors
    ///
    /// `ConfigError::NoHost` for no entry, `ConfigError::TooManyHosts` for more than
    /// `MAX_ALLOWED_HOSTS`, `ConfigError::BadHost` for an entry outside the grammar or named twice,
    /// and `ConfigError::Concurrency` for a concurrency outside 1 to
    /// [`MAX_CONCURRENCY`](crate::MAX_CONCURRENCY). The hosts are checked first.
    pub fn new(allowed_hosts: &[&str], concurrency: usize) -> Result<HttpsHalf, ConfigError> {
        HttpsHalf::with_hosts(allowed_hosts, concurrency, opener())
    }

    /// Creates a half that reads its allowed hosts from [`ALLOWED_HOSTS_INFO_KEY`] in the main
    /// bundle's `Info.plist`, at the first call. With no such key, or a value the grammar refuses,
    /// every call is refused (code 6).
    ///
    /// The concurrency is not checked here. The host refuses a half whose concurrency is outside 1
    /// to [`MAX_CONCURRENCY`](crate::MAX_CONCURRENCY) when it starts.
    pub fn from_info_plist(concurrency: usize) -> HttpsHalf {
        HttpsHalf::with_parts(
            HostSource::Read(Box::new(info_plist_hosts)),
            concurrency,
            opener(),
        )
    }

    /// Trusts `der`, one DER certificate, as the only root for the server at `host_port` (`host` or
    /// `host:port`, port 443 when none is named). The host-name check stays, and every other server
    /// gets the system's trust. The system's trust store is never changed.
    ///
    /// It exists only on Apple systems in a build made with `RUSTFLAGS="--cfg framebind_lab"`,
    /// which no crate can turn on. An unreadable certificate or a malformed `host_port` is never
    /// used: that server gets the system's trust too.
    ///
    /// For Framebind's own lab, [outside the version promise](framebind_core#what-is-promised).
    #[cfg(all(target_vendor = "apple", framebind_lab))]
    pub fn with_lab_anchor(self, host_port: &str, der: &'static [u8]) -> HttpsHalf {
        let anchor = crate::lab_anchor::LabAnchor::new(host_port, der);
        HttpsHalf::with_parts(
            self.source,
            self.concurrency,
            Some(crate::session::anchored_opener(anchor)),
        )
    }
}

#[cfg(target_vendor = "apple")]
fn opener() -> Option<SessionOpener> {
    Some(crate::session::opener())
}

#[cfg(not(target_vendor = "apple"))]
fn opener() -> Option<SessionOpener> {
    None
}

/// A half with no session answers every call `Missing`, whatever its hosts.
#[cfg(not(target_vendor = "apple"))]
fn info_plist_hosts() -> Option<String> {
    None
}

impl HttpsHalf {
    /// [`new`](Self::new) over the sessions that `open` makes. With no `open` every call is
    /// answered `Missing`.
    pub(crate) fn with_hosts(
        hosts: &[&str],
        concurrency: usize,
        open: Option<SessionOpener>,
    ) -> Result<HttpsHalf, ConfigError> {
        let hosts = AllowedHosts::new(hosts)?;
        check_concurrency(concurrency)?;
        Ok(HttpsHalf::with_parts(
            HostSource::Given(hosts),
            concurrency,
            open,
        ))
    }

    /// Checks nothing. The host refuses a concurrency outside 1 to `MAX_HALF_THREADS` when it
    /// starts.
    pub(crate) fn with_parts(
        source: HostSource,
        concurrency: usize,
        open: Option<SessionOpener>,
    ) -> HttpsHalf {
        HttpsHalf {
            source,
            read: OnceLock::new(),
            concurrency,
            engine: Engine::new(open, concurrency),
        }
    }

    /// `None` refuses every call.
    fn allowed(&self) -> Option<&AllowedHosts> {
        match &self.source {
            HostSource::Given(hosts) => Some(hosts),
            HostSource::Read(read) => self
                .read
                .get_or_init(|| hosts_of(read()?.as_str()))
                .as_ref(),
        }
    }
}

/// The allowed hosts of a bundle value. Nothing is trimmed, so a space beside a comma refuses the
/// whole value.
fn hosts_of(value: &str) -> Option<AllowedHosts> {
    let entries: Vec<&str> = value.split(',').collect();
    AllowedHosts::new(&entries).ok()
}

impl PlatformHalf for HttpsHalf {
    fn channel(&self) -> Channel {
        CHANNEL
    }

    fn concurrency(&self) -> usize {
        self.concurrency
    }

    fn call(&self, call: HalfCall) {
        self.engine.call(self.allowed(), call);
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
