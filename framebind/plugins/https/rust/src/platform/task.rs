//! The step from a call's payload to the checked, owned request that a half hands its platform's
//! HTTPS client.

use std::ffi::CStr;
use std::fmt;

use zeroize::{Zeroize, Zeroizing};

use super::{AllowedHosts, ErrorCode, WireRequest, decode_request};
use crate::Method;

/// One checked request for the platform's client. The URL, the host and the header values are
/// copies that are wiped on drop. The body is the call's own payload. `Debug` shows lengths and
/// counts only.
#[non_exhaustive]
pub struct TaskSpec {
    /// `GET`, `POST`, `PUT`, `PATCH` or `DELETE`.
    pub method: &'static CStr,
    /// The URL to send, in printable ASCII.
    pub url: Zeroizing<String>,
    /// The checked host, in lower case. The URL names it too.
    pub host: Zeroizing<String>,
    /// The checked port, 1 to 65535. The URL names it unless it is 443.
    pub port: u32,
    /// Each header's name and value, in the request's order. None is a header that the platform
    /// writes itself ([`WireRequestError::Header`](super::WireRequestError::Header)).
    pub headers: Vec<(String, Zeroizing<Vec<u8>>)>,
    /// The bound of the connect step (the name lookup, TCP and the TLS handshake), in ms.
    pub connect_timeout_ms: u32,
    /// The deadline of the whole request, in ms.
    pub deadline_ms: u32,
    /// The body. An empty body differs from none.
    pub body: Option<RequestBody>,
    // No compile error asks for a new field in the halves. Add it by hand to the Apple half's
    // `session/request.rs`, and to the desktop half's `curl_rules/settings.rs` and `winhttp_rules/`
    // (`settings.rs`, `text.rs`, `steps.rs`, `progress.rs`).
}

/// The body of a request, as the payload's own bytes. A half lends the bytes to its client and
/// drops this once the client no longer reads them, which wipes them. `Debug` shows the length
/// only.
pub struct RequestBody {
    /// The whole payload. The bytes before `start` are wiped already.
    bytes: Vec<u8>,
    start: usize,
}

impl RequestBody {
    /// Takes the last `len` bytes of `payload` and wipes every byte before them.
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

/// Never shows the URL, the host, a header or the body.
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
    /// The names of the response headers to keep, in the request's order.
    pub kept: Vec<String>,
    /// The response body's cap, as [`ReplyWriter::new`](super::ReplyWriter::new) takes it.
    pub cap: u32,
}

/// Reads `payload` as a SEND request and checks it against `hosts`. A half runs it on every call
/// before any I/O. The payload is wiped on every path, except the body, which is wiped with the
/// task.
///
/// # Errors
///
/// [`ErrorCode::Refused`] for a payload that [`decode_request`] or [`WireRequest::check`] refuses.
pub fn accept(
    mut payload: Zeroizing<Vec<u8>>,
    hosts: &AllowedHosts,
) -> Result<Accepted, ErrorCode> {
    let request = decode_request(&payload).map_err(|refusal| refusal.error_code())?;
    request
        .check(hosts)
        .map_err(|refusal| refusal.error_code())?;
    let url = request.url();
    // The body is the request's last field, and the reader refuses a byte after it, so it is the
    // payload's tail.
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

fn method_name(method: Method) -> &'static CStr {
    match method {
        Method::Get => c"GET",
        Method::Post => c"POST",
        Method::Put => c"PUT",
        Method::Patch => c"PATCH",
        Method::Delete => c"DELETE",
    }
}
