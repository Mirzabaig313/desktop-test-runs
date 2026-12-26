//! The check of a read request against the half's own allowed hosts and the framework's caps,
//! and the URL the half sends.

use std::fmt::Write as _;

use zeroize::Zeroizing;

use super::{AllowedHosts, WireRequest, WireRequestError};
use crate::config::host::HTTPS_PORT;
use crate::limits::{MAX_BODY_BYTES, MAX_CONNECT_TIMEOUT_MS, MAX_DEADLINE_MS, MAX_URL_BYTES};
use crate::request::{
    CONTENT_TYPE, SCHEME, are_headers, are_kept_names, has_header, is_body_allowed, is_path,
};

impl WireRequest<'_> {
    /// Checks the request against `hosts` and the framework's caps, as `Https::send` checks a
    /// request before it is encoded, with the same predicates. A half runs it before any
    /// connection and answers a refusal [`ErrorCode::Refused`](super::ErrorCode::Refused).
    /// Kotlin twin `RequestCheck.check`.
    ///
    /// # Errors
    ///
    /// The first refusal, in this order: [`WireRequestError::Host`], [`WireRequestError::Path`],
    /// [`WireRequestError::Url`], [`WireRequestError::Header`], [`WireRequestError::KeptHeader`], [`WireRequestError::Limits`],
    /// [`WireRequestError::Body`], and last [`WireRequestError::Header`] for a body with no `Content-Type`; each
    /// variant's doc gives its rule.
    pub fn check(&self, hosts: &AllowedHosts) -> Result<(), WireRequestError> {
        if !hosts.allows(&self.host, self.port) {
            return Err(WireRequestError::Host);
        }
        if !is_path(self.path) {
            return Err(WireRequestError::Path);
        }
        if self.url_len() > MAX_URL_BYTES {
            return Err(WireRequestError::Url);
        }
        if !are_headers(&self.headers) {
            return Err(WireRequestError::Header);
        }
        if !are_kept_names(&self.kept) {
            return Err(WireRequestError::KeptHeader);
        }
        let max_body_bytes = self.checked_body_cap().ok_or(WireRequestError::Limits)?;
        if !is_body_allowed(self.method, self.body, max_body_bytes) {
            return Err(WireRequestError::Body);
        }
        if self.body.is_some() && !has_header(&self.headers, CONTENT_TYPE) {
            return Err(WireRequestError::Header);
        }
        Ok(())
    }

    /// The URL the half sends: `https://`, the host, `:port` unless the port is 443, then the
    /// path and query. It can be shorter than the URL the app gave, which may name `:443`, so
    /// a request `Https::send` passed at the URL's cap passes here too. Kotlin twin
    /// `RequestCheck.url`.
    ///
    /// It reads the decoded fields as they are, an unlisted host or port 0 included, so a half
    /// calls it only after [`check`](Self::check) passed. Built in one buffer of its exact
    /// length, so no partial copy is freed unwiped; the buffer is wiped when the URL drops.
    pub fn url(&self) -> Zeroizing<String> {
        let mut url = Zeroizing::new(String::with_capacity(self.url_len()));
        url.push_str(SCHEME);
        url.push_str(&self.host);
        if self.names_port() {
            write!(url, ":{}", self.port).expect("a String takes every write");
        }
        url.push_str(self.path);
        url
    }

    /// The length of [`url`](Self::url), counted without building it.
    fn url_len(&self) -> usize {
        let port = if self.names_port() {
            1 + decimal_digits(self.port)
        } else {
            0
        };
        SCHEME.len() + self.host.len() + port + self.path.len()
    }

    /// Whether the URL names the port: every port but 443.
    fn names_port(&self) -> bool {
        self.port != u32::from(HTTPS_PORT)
    }

    /// The body cap, when the connect bound, the deadline and the body cap are each 1 to the
    /// framework's cap; the half's own bounds, whatever the request asks.
    fn checked_body_cap(&self) -> Option<usize> {
        let connect = (1..=MAX_CONNECT_TIMEOUT_MS).contains(&self.connect_timeout_ms);
        let deadline = (1..=MAX_DEADLINE_MS).contains(&self.deadline_ms);
        let cap = usize::try_from(self.max_body_bytes)
            .ok()
            .filter(|cap| (1..=MAX_BODY_BYTES).contains(cap));
        cap.filter(|_| connect && deadline)
    }
}

/// The number of decimal digits of `n`: 1 for 0.
fn decimal_digits(n: u32) -> usize {
    let mut digits = 1;
    let mut rest = n / 10;
    while rest > 0 {
        digits += 1;
        rest /= 10;
    }
    digits
}
