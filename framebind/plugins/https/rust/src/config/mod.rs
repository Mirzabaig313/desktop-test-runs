pub(crate) mod host;

use std::fmt;

use crate::error::ConfigError;
use crate::limits::{
    DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_DEADLINE_MS, MAX_ALLOWED_HOSTS, MAX_BODY_BYTES,
    MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS,
};

/// The hosts an app allows and the limits it sets. `Https::new` checks them.
///
/// Build it with struct-update syntax from `HttpsConfig::default()`, which allows no host and so is
/// refused on its own ([`ConfigError::NoHost`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsConfig {
    /// The hosts a request may go to, at most [`MAX_ALLOWED_HOSTS`].
    ///
    /// Each entry is one host and one port, `host` (port 443) or `host:port`, with no wildcard. The
    /// host is a lower-case DNS name of at most 253 bytes. Its labels are 1 to 63 bytes of `a-z`,
    /// `0-9` and `-`, with no `-` at either end. An IP literal is refused. The port is 1 to 65535
    /// with no leading zero.
    pub allowed_hosts: Vec<String>,
    /// The bound of the connect step (DNS, TCP and the TLS handshake), in ms. 1 to
    /// [`MAX_CONNECT_TIMEOUT_MS`], by default [`DEFAULT_CONNECT_TIMEOUT_MS`].
    pub connect_timeout_ms: u32,
    /// The deadline of the whole request, to the last byte of the body, in ms. 1 to
    /// [`MAX_DEADLINE_MS`], by default [`DEFAULT_DEADLINE_MS`].
    pub deadline_ms: u32,
    /// The largest request or response body, in bytes. 1 to [`MAX_BODY_BYTES`], which is the
    /// default.
    ///
    /// On Android one call holds up to about 4 times this cap (about 134 MB at the default), and as
    /// many calls as `HttpsPlugin`'s `concurrency` run at once. Choose both to fit the app's Java
    /// heap.
    pub max_body_bytes: usize,
}

impl Default for HttpsConfig {
    /// No allowed host, and the default limits.
    fn default() -> HttpsConfig {
        HttpsConfig {
            allowed_hosts: Vec::new(),
            connect_timeout_ms: DEFAULT_CONNECT_TIMEOUT_MS,
            deadline_ms: DEFAULT_DEADLINE_MS,
            max_body_bytes: MAX_BODY_BYTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AllowedHost {
    pub(crate) host: String,
    pub(crate) port: u16,
}

/// The hosts and ports a request may go to, in the grammar of [`HttpsConfig::allowed_hosts`]. A
/// platform half written in Rust makes its own and checks each request against it. `Debug` shows
/// the number of pairs only.
#[derive(Clone)]
pub struct AllowedHosts {
    pairs: Vec<AllowedHost>,
}

impl AllowedHosts {
    /// Checks `entries`, each `host` (port 443) or `host:port`, as [`HttpsConfig::allowed_hosts`]
    /// describes them.
    ///
    /// # Errors
    ///
    /// [`ConfigError::NoHost`] for no entry, [`ConfigError::TooManyHosts`] for more than
    /// [`MAX_ALLOWED_HOSTS`], and [`ConfigError::BadHost`] for an entry outside the grammar or a
    /// pair named twice (`host` and `host:443` are one pair).
    pub fn new(entries: &[&str]) -> Result<AllowedHosts, ConfigError> {
        let pairs = check_hosts(entries)?;
        Ok(AllowedHosts { pairs })
    }

    /// `host` must be in lower case. The port is compared as the `u32` of the message, so no value
    /// is cut to 16 bits first.
    pub(crate) fn find(&self, host: &str, port: u32) -> Option<&AllowedHost> {
        self.pairs
            .iter()
            .find(|allowed| allowed.host == host && u32::from(allowed.port) == port)
    }

    /// Whether `host`, in lower case, and `port` are one of the pairs.
    pub fn allows(&self, host: &str, port: u32) -> bool {
        self.find(host, port).is_some()
    }

    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &AllowedHost> {
        self.pairs.iter()
    }

    pub(crate) fn len(&self) -> usize {
        self.pairs.len()
    }
}

impl fmt::Debug for AllowedHosts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AllowedHosts")
            .field("pairs", &self.pairs.len())
            .finish()
    }
}

#[derive(Debug)]
pub(crate) struct CheckedConfig {
    pub(crate) hosts: AllowedHosts,
    pub(crate) connect_timeout_ms: u32,
    pub(crate) deadline_ms: u32,
    pub(crate) max_body_bytes: usize,
}

pub(crate) fn check(config: HttpsConfig) -> Result<CheckedConfig, ConfigError> {
    let hosts = AllowedHosts {
        pairs: check_hosts(&config.allowed_hosts)?,
    };
    if !(1..=MAX_CONNECT_TIMEOUT_MS).contains(&config.connect_timeout_ms) {
        return Err(ConfigError::ConnectTimeout);
    }
    if !(1..=MAX_DEADLINE_MS).contains(&config.deadline_ms) {
        return Err(ConfigError::Deadline);
    }
    if !(1..=MAX_BODY_BYTES).contains(&config.max_body_bytes) {
        return Err(ConfigError::BodyLimit);
    }
    Ok(CheckedConfig {
        hosts,
        connect_timeout_ms: config.connect_timeout_ms,
        deadline_ms: config.deadline_ms,
        max_body_bytes: config.max_body_bytes,
    })
}

/// A repeated pair is refused, so `host` and `host:443` cannot both be listed.
fn check_hosts<S: AsRef<str>>(entries: &[S]) -> Result<Vec<AllowedHost>, ConfigError> {
    if entries.is_empty() {
        return Err(ConfigError::NoHost);
    }
    if entries.len() > MAX_ALLOWED_HOSTS {
        return Err(ConfigError::TooManyHosts);
    }
    let mut hosts: Vec<AllowedHost> = Vec::with_capacity(entries.len());
    for entry in entries {
        let (host, port) = host::parse_entry(entry.as_ref()).ok_or(ConfigError::BadHost)?;
        if hosts
            .iter()
            .any(|seen| seen.host == host && seen.port == port)
        {
            return Err(ConfigError::BadHost);
        }
        hosts.push(AllowedHost {
            host: host.to_owned(),
            port,
        });
    }
    Ok(hosts)
}
