//! What an app allows and the limits it sets, and their check.

pub(crate) mod host;

use std::fmt;

use crate::error::ConfigError;
use crate::limits::{
    DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_DEADLINE_MS, MAX_ALLOWED_HOSTS, MAX_BODY_BYTES,
    MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS,
};

/// What an app allows and the limits it sets, each at most the framework's cap; checked by
/// `Https::new`. A field-bag struct (D-API-01, rule 14).
///
/// Build it with struct-update syntax from `HttpsConfig::default()`, which allows no host, so
/// the default alone is refused (`ConfigError::NoHost`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpsConfig {
    /// The hosts a request may go to, at most `MAX_ALLOWED_HOSTS`. Each entry is `host` (port
    /// 443) or `host:port`: a lower-case DNS name of 1 to 253 bytes, its labels 1 to 63 bytes
    /// (the bounds of RFC 1035) of `a-z`, `0-9` and `-` with no `-` at either end, never an IP
    /// literal, and a port of 1 to 65535 (a TCP port is 16 bits) written with no leading zero.
    /// An entry is one host and one port: no wildcard.
    pub allowed_hosts: Vec<String>,
    /// The connect bound, in ms: DNS, TCP and the TLS handshake. 1 to `MAX_CONNECT_TIMEOUT_MS`;
    /// `DEFAULT_CONNECT_TIMEOUT_MS` by default.
    pub connect_timeout_ms: u32,
    /// The whole-request deadline, in ms, to the last byte of the body. 1 to `MAX_DEADLINE_MS`;
    /// `DEFAULT_DEADLINE_MS` by default.
    pub deadline_ms: u32,
    /// The largest request or response body, in bytes. 1 to `MAX_BODY_BYTES`, which is the
    /// default.
    ///
    /// On Android one call holds about 4 times this cap at its worst (its request, the copy of
    /// the request body and two reply arrays while the reply grows or is trimmed: about 134 MB
    /// at the default), and as many calls as `HttpsPlugin`'s `concurrency` run at once, with no
    /// budget shared across them: an app sizes this cap and its concurrency to its Java heap.
    pub max_body_bytes: usize,
}

impl Default for HttpsConfig {
    /// No allowed host, `DEFAULT_CONNECT_TIMEOUT_MS`, `DEFAULT_DEADLINE_MS` and
    /// `MAX_BODY_BYTES`.
    fn default() -> HttpsConfig {
        HttpsConfig {
            allowed_hosts: Vec::new(),
            connect_timeout_ms: DEFAULT_CONNECT_TIMEOUT_MS,
            deadline_ms: DEFAULT_DEADLINE_MS,
            max_body_bytes: MAX_BODY_BYTES,
        }
    }
}

/// One allowed host and its port, as an entry names them (443 when it names no port).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AllowedHost {
    pub(crate) host: String,
    pub(crate) port: u16,
}

/// The hosts and ports a request may go to, each pair once, in the grammar of
/// `HttpsConfig::allowed_hosts`: `Https::new` checks an app's list into one, and a platform half
/// written in Rust makes its own with [`AllowedHosts::new`] and checks each request it reads
/// against it (`WireRequest::check`). Holds names and ports only, never a request. Kotlin twin
/// `AllowedHosts`.
#[derive(Clone)]
pub struct AllowedHosts {
    pairs: Vec<AllowedHost>,
}

impl AllowedHosts {
    /// The allowed pairs of `entries`, each `host` (port 443) or `host:port`, as
    /// `HttpsConfig::allowed_hosts` documents them. Kotlin twin `AllowedHosts.of`.
    ///
    /// # Errors
    ///
    /// `ConfigError::NoHost` for no entry, `ConfigError::TooManyHosts` for more than
    /// `MAX_ALLOWED_HOSTS`, and `ConfigError::BadHost` for an entry outside the grammar or a
    /// pair named twice (`host` and `host:443` are one pair).
    pub fn new(entries: &[&str]) -> Result<AllowedHosts, ConfigError> {
        let pairs = check_hosts(entries)?;
        Ok(AllowedHosts { pairs })
    }

    /// The pair of `host`, already in lower case, and `port`, if one is allowed. The port is
    /// compared as the `u32` the wire carries, so no value is cut to 16 bits first. Every pair
    /// passed the grammar, so a match is a DNS name and a port of 1 to 65535.
    pub(crate) fn find(&self, host: &str, port: u32) -> Option<&AllowedHost> {
        self.pairs
            .iter()
            .find(|allowed| allowed.host == host && u32::from(allowed.port) == port)
    }

    /// Whether `host`, in lower case, and `port` are one of the pairs. Kotlin twin
    /// `AllowedHosts.allows`.
    pub fn allows(&self, host: &str, port: u32) -> bool {
        self.find(host, port).is_some()
    }

    /// The pairs, in the order of the entries.
    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = &AllowedHost> {
        self.pairs.iter()
    }

    /// The number of pairs.
    pub(crate) fn len(&self) -> usize {
        self.pairs.len()
    }
}

/// The number of pairs; never a host or a port.
impl fmt::Debug for AllowedHosts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AllowedHosts")
            .field("pairs", &self.pairs.len())
            .finish()
    }
}

/// A configuration that passed the check: its allowed pairs, and its limits.
#[derive(Debug)]
pub(crate) struct CheckedConfig {
    pub(crate) hosts: AllowedHosts,
    pub(crate) connect_timeout_ms: u32,
    pub(crate) deadline_ms: u32,
    pub(crate) max_body_bytes: usize,
}

/// Checks `config`: the host list, then each limit.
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

/// The entries as (host, port) pairs, in order; a duplicate pair is refused, so `host` and
/// `host:443` cannot both be listed.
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
