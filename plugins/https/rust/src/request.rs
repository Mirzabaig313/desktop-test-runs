//! A request, and the checks it passes before any byte of it is encoded.

use std::fmt;
use std::time::Duration;

use zeroize::Zeroizing;

use crate::config::CheckedConfig;
use crate::config::host;
use crate::error::RequestError;
use crate::limits::{
    MAX_DEADLINE_MS, MAX_HEADER_BYTES, MAX_HEADERS, MAX_KEPT_HEADERS, MAX_KEPT_NAME_BYTES,
    MAX_URL_BYTES,
};

/// An HTTP method the plugin sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Method {
    /// `GET`, which carries no body.
    Get,
    /// `POST`.
    Post,
    /// `PUT`.
    Put,
    /// `PATCH`.
    Patch,
    /// `DELETE`.
    Delete,
}

pub(crate) const SCHEME: &str = "https://";

/// The request headers only the platform's HTTP stack may write. It makes the first four from the
/// URL and the body, and an app that sets one could make the request say something else than what
/// is sent. libcurl answers a server's 417 to `Expect` by sending the request again, its body
/// included.
const FRAMING_HEADERS: [&str; 5] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "expect",
];

pub(crate) const CONTENT_TYPE: &str = "content-type";

/// The name as the app gave it, and the value.
pub(crate) type Header = (String, Zeroizing<String>);

/// A header as the checks read it, from a `Request` and from a request that a platform half
/// decoded.
pub(crate) trait HeaderView {
    fn name(&self) -> &str;
    fn value(&self) -> &[u8];
}

impl HeaderView for Header {
    fn name(&self) -> &str {
        &self.0
    }

    fn value(&self) -> &[u8] {
        self.1.as_bytes()
    }
}

impl HeaderView for (&str, &[u8]) {
    fn name(&self) -> &str {
        self.0
    }

    fn value(&self) -> &[u8] {
        self.1
    }
}

/// One request: a method, a URL, headers, the response headers to keep, and an optional body.
///
/// Nothing is checked as it is built: `Https::send` checks the whole request before any I/O. The
/// URL, the header values and the body are wiped on drop.
pub struct Request {
    method: Method,
    url: Zeroizing<String>,
    headers: Vec<Header>,
    kept: Vec<String>,
    body: Option<Zeroizing<Vec<u8>>>,
    deadline: Option<Duration>,
    /// Lets a test see when `Https::send` drops the request.
    #[cfg(test)]
    #[expect(
        dead_code,
        reason = "only its drop matters: it counts the request's drop"
    )]
    drop_probe: DropProbe,
}

impl Request {
    /// Creates a request with no header and no body.
    pub fn new(method: Method, url: Zeroizing<String>) -> Request {
        Request {
            method,
            url,
            headers: Vec::new(),
            kept: Vec::new(),
            body: None,
            deadline: None,
            #[cfg(test)]
            drop_probe: DropProbe,
        }
    }

    /// Adds a request header.
    #[must_use]
    pub fn header(mut self, name: &str, value: Zeroizing<String>) -> Request {
        self.headers.push((name.to_owned(), value));
        self
    }

    /// Sets the body. An empty body differs from none.
    #[must_use]
    pub fn body(mut self, body: Zeroizing<Vec<u8>>) -> Request {
        self.body = Some(body);
        self
    }

    /// Asks for the value of a response header.
    #[must_use]
    pub fn keep_header(mut self, name: &str) -> Request {
        self.kept.push(name.to_owned());
        self
    }

    /// Sets the deadline of this whole request, in place of the configuration's. It counts in whole
    /// milliseconds, 1 to `MAX_DEADLINE_MS`.
    #[must_use]
    pub fn deadline(mut self, deadline: Duration) -> Request {
        self.deadline = Some(deadline);
        self
    }

    /// Keeps the names, which the reply's decoder needs, and wipes the rest of the request.
    pub(crate) fn into_kept(self) -> Vec<String> {
        self.kept
    }
}

/// Never shows the path, the query, a header value or the body. The host and the path's length are
/// `None` for a malformed URL, so that it shows nothing of itself.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parsed = parse_url(&self.url).ok();
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("host", &parsed.as_ref().map(|url| url.host.as_str()))
            .field("path_len", &parsed.as_ref().map(|url| url.path.len()))
            .field("headers", &self.headers.len())
            .field("body_len", &self.body.as_ref().map(|body| body.len()))
            .finish()
    }
}

/// A request that passed every check, with what its encoding needs.
pub(crate) struct Checked<'a> {
    pub(crate) method: Method,
    pub(crate) host: &'a str,
    pub(crate) port: u16,
    pub(crate) path: &'a str,
    pub(crate) headers: &'a [Header],
    pub(crate) kept: &'a [String],
    pub(crate) body: Option<&'a [u8]>,
    pub(crate) connect_timeout_ms: u32,
    pub(crate) deadline_ms: u32,
    pub(crate) max_body_bytes: usize,
}

/// The parts of a URL that passed the form checks. The host is in lower case.
struct ParsedUrl<'a> {
    host: Zeroizing<String>,
    port: u16,
    path: &'a str,
}

/// Checks the URL, the headers, the kept names, the body and the deadline, in that order.
pub(crate) fn check<'a>(
    request: &'a Request,
    config: &'a CheckedConfig,
) -> Result<Checked<'a>, RequestError> {
    let url = parse_url(&request.url)?;
    let allowed = config
        .hosts
        .find(&url.host, u32::from(url.port))
        .ok_or(RequestError::Host)?;
    if !are_headers(&request.headers) {
        return Err(RequestError::Header);
    }
    if !are_kept_names(&request.kept) {
        return Err(RequestError::KeptHeader);
    }
    let body = request.body.as_ref().map(|body| body.as_slice());
    if !is_body_allowed(request.method, body, config.max_body_bytes) {
        return Err(RequestError::Body);
    }
    if body.is_some() && !has_header(&request.headers, CONTENT_TYPE) {
        return Err(RequestError::Header);
    }
    let deadline_ms = match request.deadline {
        Some(deadline) => deadline_ms(deadline)?,
        None => config.deadline_ms,
    };
    Ok(Checked {
        method: request.method,
        host: &allowed.host,
        port: allowed.port,
        path: url.path,
        headers: &request.headers,
        kept: &request.kept,
        body,
        connect_timeout_ms: config.connect_timeout_ms,
        deadline_ms,
        max_body_bytes: config.max_body_bytes,
    })
}

/// The URL's form, host and path checks, without the allowed list.
///
/// The authority ends at the first `/` or `?`, as in RFC 3986. A `#` is refused before.
fn parse_url(url: &str) -> Result<ParsedUrl<'_>, RequestError> {
    if url.len() > MAX_URL_BYTES || url.contains('#') {
        return Err(RequestError::Url);
    }
    let rest = url.strip_prefix(SCHEME).ok_or(RequestError::Url)?;
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if authority.contains('@') {
        return Err(RequestError::Url);
    }
    // The grammar takes lower case only, and the allowed list holds lower case.
    let mut host = Zeroizing::new(authority.to_ascii_lowercase());
    let (host_len, port) = host::parse_entry(&host)
        .map(|(name, port)| (name.len(), port))
        .ok_or(RequestError::Host)?;
    host.truncate(host_len);
    if !is_path(path) {
        return Err(RequestError::Path);
    }
    Ok(ParsedUrl { host, port, path })
}

/// Whether `path` starts with one `/` (a client may read `//` as a new host), holds only printable
/// ASCII other than space, `\` (which some parsers read as `/`) and `#` (a fragment), and has no
/// dot segment before its query.
pub(crate) fn is_path(path: &str) -> bool {
    let before_query = path.split('?').next().unwrap_or(path);
    path.starts_with('/')
        && !path.starts_with("//")
        && path
            .bytes()
            .all(|b| b.is_ascii_graphic() && b != b'\\' && b != b'#')
        && !before_query.split('/').any(is_dot_segment)
}

const DOT_SEGMENTS: [&str; 6] = [".", "%2e", "..", ".%2e", "%2e.", "%2e%2e"];

/// Whether `segment` is `.` or `..`, each dot also written `%2e`. A URL parser can resolve such a
/// segment, so the path sent would differ from the path checked.
fn is_dot_segment(segment: &str) -> bool {
    DOT_SEGMENTS
        .iter()
        .any(|dots| segment.eq_ignore_ascii_case(dots))
}

/// Checks the count, the bytes together, each name and value, repeated names and framing headers.
pub(crate) fn are_headers<H: HeaderView>(headers: &[H]) -> bool {
    if headers.len() > MAX_HEADERS {
        return false;
    }
    let bytes: usize = headers
        .iter()
        .map(|header| header.name().len() + header.value().len())
        .sum();
    if bytes > MAX_HEADER_BYTES {
        return false;
    }
    headers.iter().enumerate().all(|(i, header)| {
        let name = header.name();
        let framing = has_name(FRAMING_HEADERS.iter().copied(), name);
        is_token(name)
            && is_header_value(header.value())
            && !framing
            && !has_header(&headers[..i], name)
    })
}

/// Checks the count, each name, and repeated names.
pub(crate) fn are_kept_names<S: AsRef<str>>(kept: &[S]) -> bool {
    if kept.len() > MAX_KEPT_HEADERS {
        return false;
    }
    kept.iter().enumerate().all(|(i, name)| {
        let name = name.as_ref();
        let repeated = has_name(kept[..i].iter().map(AsRef::as_ref), name);
        is_token(name) && name.len() <= MAX_KEPT_NAME_BYTES && !repeated
    })
}

/// No body on a `GET`, as Android's stack turns a `GET` with a body into a `POST`.
pub(crate) fn is_body_allowed(method: Method, body: Option<&[u8]>, max_body_bytes: usize) -> bool {
    match body {
        Some(_) if method == Method::Get => false,
        Some(body) => body.len() <= max_body_bytes,
        None => true,
    }
}

/// Compared as the `u128` that `as_millis` gives, so no value wraps before the check.
fn deadline_ms(deadline: Duration) -> Result<u32, RequestError> {
    u32::try_from(deadline.as_millis())
        .ok()
        .filter(|ms| (1..=MAX_DEADLINE_MS).contains(ms))
        .ok_or(RequestError::Limits)
}

/// Ignores ASCII case.
pub(crate) fn has_header<H: HeaderView>(headers: &[H], name: &str) -> bool {
    has_name(headers.iter().map(HeaderView::name), name)
}

/// Ignores ASCII case, as HTTP compares field names.
fn has_name<'n>(mut names: impl Iterator<Item = &'n str>, name: &str) -> bool {
    names.any(|seen| seen.eq_ignore_ascii_case(name))
}

/// An HTTP token (RFC 9110, section 5.6.2): one or more `tchar`s.
fn is_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// Printable ASCII and tab only, so no CR or LF can end the header early. The reply's decoder and
/// writer hold a kept value to the same set.
pub(crate) fn is_header_value(value: &[u8]) -> bool {
    value
        .iter()
        .all(|&b| b == b'\t' || (b' '..=b'~').contains(&b))
}

#[cfg(test)]
thread_local! {
    static DROPPED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A field of every request in test builds, which counts its drop in `DROPPED`.
#[cfg(test)]
struct DropProbe;

#[cfg(test)]
impl Drop for DropProbe {
    fn drop(&mut self) {
        DROPPED.with(|n| n.set(n.get() + 1));
    }
}

#[cfg(test)]
pub(crate) fn dropped_on_this_thread() -> u32 {
    DROPPED.with(std::cell::Cell::get)
}
