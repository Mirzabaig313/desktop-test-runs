//! The HTTPS plugin's platform half: a [`PlatformHalf`] on the plugin's own channel, with its
//! allowed hosts and its engine.

use std::fmt;
use std::sync::OnceLock;

use framebind_core::plugin::{Channel, HalfCall, PlatformHalf};
use framebind_plugin_https::platform::{AllowedHosts, check_concurrency};
use framebind_plugin_https::{CHANNEL, ConfigError};

use crate::engine::{Engine, SessionOpener};
#[cfg(target_vendor = "apple")]
use crate::session::info_plist_hosts;

/// The key of the app bundle's `Info.plist` whose string value lists the allowed hosts, entries
/// split at each `,` with nothing trimmed (`api.example.com,api.example.com:8443`). Kotlin twin
/// `HttpsPlugin.ALLOWED_HOSTS_META_DATA`, the manifest meta-data of the same name.
pub const ALLOWED_HOSTS_INFO_KEY: &str = "dev.framebind.plugin.https.ALLOWED_HOSTS";

/// Reads the value of [`ALLOWED_HOSTS_INFO_KEY`]: `None` when the bundle has no such key or its
/// value is not a string.
pub(crate) type HostsReader = Box<dyn Fn() -> Option<String> + Send + Sync>;

/// Where the half's allowed hosts come from.
pub(crate) enum HostSource {
    /// The app's list, checked when the half was made.
    Given(AllowedHosts),
    /// The bundle's value, read at the first call; with no value, or one the grammar refuses,
    /// every call is refused (code 6).
    Read(HostsReader),
}

/// The HTTPS plugin's platform half on Apple systems, over `NSURLSession`; the twin of the
/// Kotlin class `HttpsPlugin`. An app registers it in its `app!` line with
/// `AppConfig::platform_half`, beside the Rust half `framebind_plugin_https::Https`, which sends
/// the requests.
///
/// Its channel is `framebind_plugin_https::CHANNEL` itself, so its name, its flag and its limit
/// cannot drift from the Rust half's. Each call reads and checks the request again against the
/// half's own allowed hosts and the framework's caps before any connection, and is answered
/// once: with the reply, or with one of the wire's error codes. The half makes its session at
/// the first call that passes the checks, so an app that never calls makes none, and the host's
/// close cancels every task and lets go of the session. `Debug` shows the concurrency and the
/// count of running calls, never a host.
///
/// Off Apple systems the half has no session, and every call is answered as with no half
/// (`PluginError::Missing`).
pub struct HttpsHalf {
    source: HostSource,
    /// The bundle's hosts, once read.
    read: OnceLock<Option<AllowedHosts>>,
    concurrency: usize,
    engine: Engine,
}

impl HttpsHalf {
    /// A half that allows `allowed_hosts` and runs `concurrency` calls at once; the twin of
    /// `HttpsPlugin(allowedHosts, concurrency)`. Each entry is `host` or `host:port` in the
    /// grammar of `framebind_plugin_https::HttpsConfig::allowed_hosts`.
    ///
    /// # Errors
    ///
    /// `ConfigError::NoHost` for no entry, `ConfigError::TooManyHosts` for more than
    /// `MAX_ALLOWED_HOSTS`, `ConfigError::BadHost` for an entry outside the grammar or a host and
    /// port named twice, and `ConfigError::Concurrency` for a concurrency outside 1 to
    /// [`MAX_CONCURRENCY`](crate::MAX_CONCURRENCY); the hosts are checked first. An app registers
    /// no half then, and the channel answers `Unavailable`.
    pub fn new(allowed_hosts: &[&str], concurrency: usize) -> Result<HttpsHalf, ConfigError> {
        HttpsHalf::with_hosts(allowed_hosts, concurrency, opener())
    }

    /// A half whose allowed hosts are the value of [`ALLOWED_HOSTS_INFO_KEY`] in the main
    /// bundle's `Info.plist`, read at the first call, which runs `concurrency` calls at once;
    /// the twin of `HttpsPlugin(concurrency)`. With no such key, a value that is not a string or
    /// a value the grammar refuses, every call is answered code 6 (refused).
    ///
    /// The concurrency is not checked here: the host refuses a half whose concurrency is outside
    /// 1 to [`MAX_CONCURRENCY`](crate::MAX_CONCURRENCY) when it starts.
    pub fn from_info_plist(concurrency: usize) -> HttpsHalf {
        HttpsHalf::with_parts(
            HostSource::Read(Box::new(info_plist_hosts)),
            concurrency,
            opener(),
        )
    }

    /// This half, trusting `der` (one DER certificate) as the only root for the server at
    /// `host_port` (`host` or `host:port`, port 443 when none is named), with the host-name
    /// check kept; every other server gets the system's trust. For a measure build and the
    /// loopback tests only: it exists only in a build made with `RUSTFLAGS="--cfg framebind_lab"`,
    /// which no crate can turn on and no store build sets.
    /// The system's trust store is never changed. On Apple systems only.
    ///
    /// A certificate the system cannot read, or a `host_port` that names no host and port, is
    /// never used: that server gets the system's trust too.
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

/// The opener of the platform's session, with the system's trust.
#[cfg(target_vendor = "apple")]
fn opener() -> Option<SessionOpener> {
    Some(crate::session::opener())
}

/// None: this crate has a session for Apple systems only.
#[cfg(not(target_vendor = "apple"))]
fn opener() -> Option<SessionOpener> {
    None
}

/// No bundle to read. A half with no session answers every call `Missing` whatever its hosts.
#[cfg(not(target_vendor = "apple"))]
fn info_plist_hosts() -> Option<String> {
    None
}

impl HttpsHalf {
    /// A half that allows `hosts` and runs `concurrency` calls at once over the sessions `open`
    /// makes (`None`: every call is answered `Missing`): [`new`](Self::new)'s checks, in its order.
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

    /// A half whose hosts come from `source`, which runs `concurrency` calls at once and opens
    /// its session with `open` at the first call that passes its checks. The host refuses a
    /// half whose concurrency is outside 1 to `MAX_HALF_THREADS` when it starts.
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

    /// The allowed hosts, the bundle's read on the first call; `None` refuses every call.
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

/// The allowed hosts of a bundle value, entries split at each `,` with nothing trimmed, so a
/// space beside a comma is part of an entry and refuses it; `None` for a value the grammar
/// refuses. Kotlin twin `AllowedHosts.fromMetaData`.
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
