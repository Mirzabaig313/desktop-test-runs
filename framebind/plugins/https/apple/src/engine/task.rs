//! The task the engine hands a session: a request that passed every check, owned, with the
//! body lent as the payload's own bytes.

use std::fmt;

use framebind_plugin_https::Method;
use framebind_plugin_https::platform::{AllowedHosts, ErrorCode, decode_request};
use zeroize::{Zeroize, Zeroizing};

/// One request for the session, owned: the method's name, the URL, the headers, the deadline
/// and the body. The URL and every header value are copies wiped on drop; the body is the
/// call's own payload, every byte before the body wiped. `Debug` shows lengths and counts only.
pub(crate) struct TaskSpec {
    /// `GET`, `POST`, `PUT`, `PATCH` or `DELETE`.
    pub(crate) method: &'static str,
    /// The URL the request's fields name ([`WireRequest::url`]); the session reads its parse of
    /// it back and refuses one that differs ([`StartError::UrlMismatch`](super::StartError)).
    ///
    /// [`WireRequest::url`]: framebind_plugin_https::platform::WireRequest::url
    pub(crate) url: Zeroizing<String>,
    /// Each header's name and value, in the request's order; already free of the headers the
    /// platform writes itself (`Host`, `Content-Length`, `Transfer-Encoding`, `Connection`).
    pub(crate) headers: Vec<(String, Zeroizing<Vec<u8>>)>,
    /// The request's deadline, in ms, which the session sets as the request's idle bound
    /// (`timeoutInterval`). The connect bound is not mapped: no event of the platform marks the
    /// end of the connect step, so the deadline bounds it too.
    pub(crate) timeout_ms: u32,
    /// The body, absent on a request with none; an empty body differs from none.
    pub(crate) body: Option<RequestBody>,
}

/// The body of a request, as the payload's own bytes: no copy is made. The session lends them
/// to the platform for as long as it keeps them, and drops this when the platform lets go;
/// every byte is wiped then. `Debug` shows the length only.
pub(crate) struct RequestBody {
    /// The whole payload: the bytes before `start` are wiped already.
    bytes: Vec<u8>,
    start: usize,
}

impl RequestBody {
    /// The last `len` bytes of `payload` as the body, every byte before them wiped now.
    fn from_tail(mut payload: Vec<u8>, len: usize) -> RequestBody {
        let start = payload.len() - len;
        payload[..start].zeroize();
        RequestBody {
            bytes: payload,
            start,
        }
    }

    /// The body's bytes.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes[self.start..]
    }

    /// The whole buffer lent, the wiped bytes before the body included.
    #[cfg(test)]
    pub(crate) fn lent(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for RequestBody {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

impl fmt::Debug for RequestBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequestBody")
            .field("len", &self.bytes().len())
            .finish()
    }
}

/// The method's name, the URL's length, the header count and the body's length; never the
/// URL, a header or the body.
impl fmt::Debug for TaskSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskSpec")
            .field("method", &self.method)
            .field("url_len", &self.url.len())
            .field("headers", &self.headers.len())
            .field("timeout_ms", &self.timeout_ms)
            .field(
                "body_len",
                &self.body.as_ref().map(|body| body.bytes().len()),
            )
            .finish()
    }
}

/// A request that passed every check: the task, and what the reply needs from the request.
pub(crate) struct Accepted {
    pub(crate) task: TaskSpec,
    /// The response headers to keep, in the request's order: HTTP tokens, never a value.
    pub(crate) kept: Vec<String>,
    /// The body cap, as the wire carries it.
    pub(crate) cap: u32,
}

/// Reads `payload` as a SEND request and checks it against `hosts`; the task to start, or the
/// code that refuses it. The payload is wiped on every path, but for the body it lends the
/// task.
pub(crate) fn accept(
    payload: Vec<u8>,
    hosts: Option<&AllowedHosts>,
) -> Result<Accepted, ErrorCode> {
    let mut payload = Zeroizing::new(payload);
    let hosts = hosts.ok_or(ErrorCode::Refused)?;
    let request = decode_request(&payload).map_err(|refusal| refusal.error_code())?;
    request
        .check(hosts)
        .map_err(|refusal| refusal.error_code())?;
    let method = method_name(request.method()).ok_or(ErrorCode::Refused)?;
    let headers = request
        .headers()
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Zeroizing::new(value.to_vec())))
        .collect();
    let kept = request
        .kept()
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let (url, timeout_ms, cap) = (
        request.url(),
        request.deadline_ms(),
        request.max_body_bytes(),
    );
    // The body is the request's last field, and nothing follows it (the reader refuses a byte
    // after it), so it is the payload's tail.
    let body_len = request.body().map(<[u8]>::len);
    drop(request);
    let body = body_len.map(|len| RequestBody::from_tail(std::mem::take(&mut *payload), len));
    let task = TaskSpec {
        method,
        url,
        headers,
        timeout_ms,
        body,
    };
    Ok(Accepted { task, kept, cap })
}

/// The name the platform sends for `method`; `None` for a method this half does not know,
/// which it refuses.
fn method_name(method: Method) -> Option<&'static str> {
    match method {
        Method::Get => Some("GET"),
        Method::Post => Some("POST"),
        Method::Put => Some("PUT"),
        Method::Patch => Some("PATCH"),
        Method::Delete => Some("DELETE"),
        _ => None,
    }
}
