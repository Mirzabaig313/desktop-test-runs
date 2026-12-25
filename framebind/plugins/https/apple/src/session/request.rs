//! The `NSMutableURLRequest` of a checked task (design 4.2): the URL read back from the
//! platform's parse, the method, the headers, the idle bound and the body lent with no copy.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Mutex;

use block2::RcBlock;
use framebind_plugin_https::platform::{RequestBody, TaskSpec};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_foundation::{NSData, NSMutableURLRequest, NSString, NSURL, NSURLComponents};

use super::{lock, text_is};
use crate::engine::StartError;

/// The scheme of every URL the half sends.
const SCHEME: &str = "https";

/// The bodies the data's deallocator dropped, for the test that it runs.
#[cfg(test)]
pub(super) static BODIES_DROPPED: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// The port of a URL that names none.
const HTTPS_PORT: u16 = 443;

/// The request of `task`. The URL's string, the header names and values and the method become
/// Foundation strings, which cannot be wiped; the body is lent as the payload's own bytes.
///
/// # Errors
///
/// [`StartError::UrlMismatch`] when the platform does not parse the URL or reads it back as
/// another scheme, host, port, path or query, or with a user, a password or a fragment; and
/// [`StartError::Failed`] for a method or a header value that is not text, which the check before
/// already refuses. `task` is dropped then, which wipes its copies and its body.
pub(super) fn build(task: TaskSpec) -> Result<Retained<NSMutableURLRequest>, StartError> {
    let TaskSpec {
        method,
        url,
        headers,
        deadline_ms,
        body,
        // Left out: `host` and `port`, which the URL names, and `connect_timeout_ms`, since no
        // event of the platform marks the end of the connect step, so the deadline bounds that
        // step too. The type may grow, so the compiler does not ask for a field added later: map
        // it here or name it in this list.
        ..
    } = task;
    let parsed = NSURL::URLWithString(&NSString::from_str(&url)).ok_or(StartError::UrlMismatch)?;
    if !reads_back(&parsed, &url) {
        return Err(StartError::UrlMismatch);
    }
    let request = NSMutableURLRequest::requestWithURL(&parsed);
    let method = method.to_str().map_err(|_| StartError::Failed)?;
    request.setHTTPMethod(&NSString::from_str(method));
    for (name, value) in &headers {
        let value = std::str::from_utf8(value).map_err(|_| StartError::Failed)?;
        request.setValue_forHTTPHeaderField(
            Some(&NSString::from_str(value)),
            &NSString::from_str(name),
        );
    }
    // An idle bound, reset whenever data arrives; it bounds the connect step too.
    request.setTimeoutInterval(f64::from(deadline_ms) / 1_000.0);
    if let Some(body) = body {
        request.setHTTPBody(Some(&lent(body)));
    }
    Ok(request)
}

/// Whether the platform's parse of `sent` gives it back as sent: `https`, the host and port of
/// the URL (443 when it names none), its path and query as written, no user, no password and no
/// fragment, and the whole string unchanged, so a parse that rewrote a byte is refused. The
/// twin of the Kotlin half's `urlMatches`. Each part is compared as a Foundation string, so no
/// Rust copy of the URL, which can hold a token in its query, is made and freed unwiped.
pub(super) fn reads_back(url: &NSURL, sent: &str) -> bool {
    let Some((host, port, path)) = parts(sent) else {
        return false;
    };
    let Some(components) = NSURLComponents::componentsWithURL_resolvingAgainstBaseURL(url, false)
    else {
        return false;
    };
    let (path, query) = match path.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (path, None),
    };
    let read_port = url.port().map(|port| port.integerValue());
    same(url.absoluteString(), Some(sent))
        && same(url.scheme(), Some(SCHEME))
        && same(url.host(), Some(host))
        && read_port.map_or(port == HTTPS_PORT, |read| {
            i64::try_from(read) == Ok(i64::from(port))
        })
        && url.user().is_none()
        && url.password().is_none()
        && url.fragment().is_none()
        && same(components.percentEncodedPath(), Some(path))
        && same(components.percentEncodedQuery(), query)
}

/// Whether a Foundation string read back is `expected`: both absent, or the same text.
fn same(read: Option<Retained<NSString>>, expected: Option<&str>) -> bool {
    match (read, expected) {
        (None, None) => true,
        (Some(read), Some(expected)) => text_is(&read, expected),
        _ => false,
    }
}

/// The host, port and path with its query of a URL in the form `WireRequest::url` writes:
/// `https://`, the host, `:` and the port unless it is 443, then the path from its `/`.
fn parts(url: &str) -> Option<(&str, u16, &str)> {
    let rest = url.strip_prefix("https://")?;
    let slash = rest.find('/')?;
    let (authority, path) = rest.split_at(slash);
    match authority.split_once(':') {
        // The form names no port 443, so a URL that does is not one it wrote.
        Some((host, port)) => Some((host, port.parse().ok().filter(|&p| p != HTTPS_PORT)?, path)),
        None => Some((authority, HTTPS_PORT, path)),
    }
}

/// The body as data that reads the payload's own bytes, with no copy. The data owns the body
/// through its deallocator, which drops it, wiping every byte, when the platform lets go of the
/// data. An empty body is empty data, and the body drops at once.
fn lent(body: RequestBody) -> Retained<NSData> {
    let len = body.bytes().len();
    if len == 0 {
        return NSData::new();
    }
    let bytes = NonNull::from(body.bytes()).cast::<c_void>();
    // Moving the body moves its `Vec`'s handle, never its bytes, so `bytes` stays valid.
    let held = Mutex::new(Some(body));
    let deallocator = RcBlock::new(move |_: NonNull<c_void>, _: usize| {
        let body = lock(&held).take();
        #[cfg(test)]
        if body.is_some() {
            BODIES_DROPPED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        drop(body);
    });
    // SAFETY: `bytes` points at the `len` bytes of the body's buffer, which the deallocator
    // block owns: they stay allocated and unchanged until the data calls the block, which drops
    // the body, and the data reads them only before that call (`initWithBytesNoCopy:` keeps the
    // pointer and calls the deallocator once, when the data is freed).
    unsafe {
        NSData::initWithBytesNoCopy_length_deallocator(
            NSData::alloc(),
            bytes,
            len,
            Some(&deallocator),
        )
    }
}
