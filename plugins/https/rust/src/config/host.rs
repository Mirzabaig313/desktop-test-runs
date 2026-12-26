//! The host and port grammar of an allowed-host entry, in one place so that every check of a host
//! or a port uses the same definition.

use crate::limits::{MAX_HOST_BYTES, MAX_LABEL_BYTES};

/// The port of an allowed-host entry that names none.
pub(crate) const HTTPS_PORT: u16 = 443;

/// Whether `host` is a lower-case DNS name this plugin accepts: 1 to `MAX_HOST_BYTES` bytes of
/// dot-separated labels, each 1 to `MAX_LABEL_BYTES` bytes of ASCII lower-case letters, digits
/// and `-`, with no `-` at either end of a label, and not an IP literal.
///
/// An upper-case letter is refused: the caller passes lower case only. A bracketed IPv6 literal
/// fails on its `[`, `]` and `:`.
pub(crate) fn is_host(host: &str) -> bool {
    if host.is_empty() || host.len() > MAX_HOST_BYTES {
        return false;
    }
    host.split('.').all(is_label) && !ends_in_number(host)
}

/// One label: 1 to `MAX_LABEL_BYTES` bytes of `a-z`, `0-9` and `-`, not starting or ending with
/// `-`.
fn is_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    let (Some(&first), Some(&last)) = (bytes.first(), bytes.last()) else {
        return false;
    };
    bytes.len() <= MAX_LABEL_BYTES
        && first != b'-'
        && last != b'-'
        && bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether the last label is a number, as the WHATWG URL standard's host parser reads one ("ends
/// in a number"): digits only, or `0x` with hex digits only (none counts too). Such a host is
/// parsed as an IPv4 address (`10.0.0.1`, `0x7f.0.0.1`, `12345`), so it is refused rather than
/// sent to a resolver that may read it as one. Labels are lower case here, so `0X` never reaches
/// this check.
fn ends_in_number(host: &str) -> bool {
    let last = host.rsplit('.').next().unwrap_or(host);
    if let Some(hex) = last.strip_prefix("0x") {
        return hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    last.bytes().all(|b| b.is_ascii_digit())
}

/// The most digits of a port: 65535, the largest 16-bit TCP port, has five.
const MAX_PORT_DIGITS: usize = 5;

/// A port: 1 to `MAX_PORT_DIGITS` ASCII digits, no leading zero, 1 to 65535. Checked byte by
/// byte because `str::parse` takes a leading `+`.
pub(crate) fn parse_port(port: &str) -> Option<u16> {
    let bytes = port.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_PORT_DIGITS || bytes[0] == b'0' {
        return None;
    }
    let mut value: u32 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(b - b'0');
    }
    u16::try_from(value).ok()
}

/// An allowed-host entry, `host` or `host:port`, as its host and port: `host` alone means
/// [`HTTPS_PORT`]. `None` when either part is refused.
pub(crate) fn parse_entry(entry: &str) -> Option<(&str, u16)> {
    let (host, port) = match entry.split_once(':') {
        Some((host, port)) => (host, parse_port(port)?),
        None => (entry, HTTPS_PORT),
    };
    is_host(host).then_some((host, port))
}
