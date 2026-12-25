//! The step from a call's payload to the request a half hands its platform's HTTPS client: read,
//! checked, owned, with the body kept as the payload's own bytes.

use std::ffi::CStr;
use std::fmt;

use zeroize::{Zeroize, Zeroizing};

use super::{AllowedHosts, ErrorCode, WireRequest, decode_request};
use crate::Method;

/// One request for the platform's client, owned: what [`accept`] made of a payload that passed
/// every check. The URL, the host and every header value are copies wiped on drop; the body is
/// the call's own payload, every byte before the body wiped. `Debug` shows lengths and counts
/// only.
#[non_exhaustive]
pub struct TaskSpec {
    /// `GET`, `POST`, `PUT`, `PATCH` or `DELETE`; a C string, as a C library takes it.
    pub method: &'static CStr,
    /// The URL to send, of printable ASCII: [`WireRequest::url`].
    pub url: Zeroizing<String>,
    /// The checked host, lower case, which the URL names too.
    pub host: Zeroizing<String>,
    /// The checked port, 1 to 65535, which the URL names unless it is 443.
    pub port: u32,
    /// Each header's name and value, in the request's order: an HTTP token, and printable ASCII
    /// and tab. None is a header the platform writes itself
    /// ([`Refusal::Header`](super::Refusal::Header)).
    pub headers: Vec<(String, Zeroizing<Vec<u8>>)>,
    /// The connect bound, in ms: the name lookup, TCP and the TLS handshake.
    pub connect_timeout_ms: u32,
    /// The whole request's deadline, in ms.
    pub deadline_ms: u32,
    /// The body, absent on a request with none; an empty body differs from none.
    pub body: Option<RequestBody>,
    // A field added here is read by hand in each half: the Apple half's `session/request.rs`, and
    // the desktop half's `curl_rules/settings.rs` and `winhttp_rules/` (`settings.rs`, `text.rs`,
    // `steps.rs`, `progress.rs`). No compile error asks for it there.
}

/// The body of a request, as the payload's own bytes: no copy is made. A half lends the bytes to
/// its client for as long as the client reads them, and drops this after; every byte is wiped
/// then. `Debug` shows the length only.
pub struct RequestBody {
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

    /// The body's bytes. They stay where they are when the `RequestBody` moves.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[self.start..]
    }

    /// The whole buffer, the wiped bytes before the body included.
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

/// The method's name, the URL's length, the header count, the bounds and the body's length;
/// never the URL, the host, a header or the body.
impl fmt::Debug for TaskSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskSpec")
            .field("method", &self.method)
            .field("url_len", &self.url.len())
            .field("headers", &self.headers.len())
            .field("connect_timeout_ms", &self.connect_timeout_ms)
            .field("deadline_ms", &self.deadline_ms)
            .field("body", &self.body)
            .finish_non_exhaustive()
    }
}

/// A request that passed every check: the task, and what the reply needs from the request.
#[derive(Debug)]
#[non_exhaustive]
pub struct Accepted {
    /// What the platform's client sends.
    pub task: TaskSpec,
    /// The response headers to keep, in the request's order: HTTP tokens, never a value.
    pub kept: Vec<String>,
    /// The response body's cap, as [`ReplyWriter::new`](super::ReplyWriter::new) takes it.
    pub cap: u32,
}

/// Reads `payload` as a SEND request and checks it against `hosts`; the task to send. A half runs
/// it on every call before any I/O. The payload is wiped on every path, but for the body the task
/// keeps, which is wiped with the task.
///
/// # Errors
///
/// [`ErrorCode::Refused`] for a payload that [`decode_request`] or [`WireRequest::check`]
/// refuses.
pub fn accept(payload: Vec<u8>, hosts: &AllowedHosts) -> Result<Accepted, ErrorCode> {
    let mut payload = Zeroizing::new(payload);
    let request = decode_request(&payload).map_err(|refusal| refusal.error_code())?;
    request
        .check(hosts)
        .map_err(|refusal| refusal.error_code())?;
    let url = request.url();
    // The body is the request's last field, and nothing follows it (the reader refuses a byte
    // after it), so it is the payload's tail.
    let body_len = request.body().map(<[u8]>::len);
    let WireRequest {
        host,
        port,
        method,
        headers,
        kept,
        connect_timeout_ms,
        deadline_ms,
        max_body_bytes,
        ..
    } = request;
    let headers = headers
        .into_iter()
        .map(|(name, value)| (name.to_owned(), Zeroizing::new(value.to_vec())))
        .collect();
    let kept = kept.into_iter().map(str::to_owned).collect();
    let body = body_len.map(|len| RequestBody::from_tail(std::mem::take(&mut *payload), len));
    let task = TaskSpec {
        method: method_name(method),
        url,
        host,
        port,
        headers,
        connect_timeout_ms,
        deadline_ms,
        body,
    };
    Ok(Accepted {
        task,
        kept,
        cap: max_body_bytes,
    })
}

/// The name of `method`.
fn method_name(method: Method) -> &'static CStr {
    match method {
        Method::Get => c"GET",
        Method::Post => c"POST",
        Method::Put => c"PUT",
        Method::Patch => c"PATCH",
        Method::Delete => c"DELETE",
    }
}
