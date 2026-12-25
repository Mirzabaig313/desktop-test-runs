//! The test-only trust, behind the feature `lab-anchor`: one certificate as the only root for one
//! host and port, the host-name check kept.

use framebind_plugin_https::platform::AllowedHosts;

/// The digits of base64 (RFC 4648, section 4).
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// One server and the certificate the half trusts for it.
pub(crate) struct LabAnchor {
    server: AllowedHosts,
    der: &'static [u8],
}

impl LabAnchor {
    /// The anchor `der` for `host_port`, `host` or `host:port` (port 443 when none is named);
    /// `None` when that is outside the allowed hosts' grammar, since no request reaches such a
    /// server.
    pub(crate) fn new(host_port: &str, der: &'static [u8]) -> Option<LabAnchor> {
        let server = AllowedHosts::new(&[&host_port.to_ascii_lowercase()]).ok()?;
        Some(LabAnchor { server, der })
    }

    /// The certificate in PEM when `host` and `port` are the anchor's own, else `None`.
    pub(crate) fn pem_for(&self, host: &str, port: u32) -> Option<Vec<u8>> {
        self.server.allows(host, port).then(|| pem(self.der))
    }
}

/// `der` as a PEM certificate (RFC 7468).
fn pem(der: &[u8]) -> Vec<u8> {
    let digits: Vec<u8> = der.chunks(3).flat_map(base64_digits).collect();
    let mut pem = b"-----BEGIN CERTIFICATE-----\n".to_vec();
    for line in digits.chunks(64) {
        pem.extend_from_slice(line);
        pem.push(b'\n');
    }
    pem.extend_from_slice(b"-----END CERTIFICATE-----\n");
    pem
}

/// The four digits of one to three bytes.
fn base64_digits(chunk: &[u8]) -> [u8; 4] {
    let byte = |at: usize| usize::from(chunk.get(at).copied().unwrap_or(0));
    let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
    std::array::from_fn(|at| {
        if at > chunk.len() {
            b'='
        } else {
            BASE64[bits >> (18 - 6 * at) & 63]
        }
    })
}

#[cfg(test)]
mod tests;
