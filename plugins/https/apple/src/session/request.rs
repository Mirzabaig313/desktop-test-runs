//! The `NSMutableURLRequest` of a checked task.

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

const SCHEME: &str = "https";

/// Counts the bodies the data's deallocator dropped, for a test.
#[cfg(test)]
pub(super) static BODIES_DROPPED: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

const HTTPS_PORT: u16 = 443;

/// The URL, the headers and the method become Foundation strings, which cannot be wiped. The body
/// is lent as the payload's own bytes.
///
/// # Errors
///
/// [`StartError::UrlMismatch`] when the platform does not parse the URL or reads it back as another
/// scheme, host, port, path or query, or with a user, a password or a fragment.
/// [`StartError::Failed`] for a method or a header value that is not text, which the check before
/// already refuses.
pub(super) fn build(task: TaskSpec) -> Result<Retained<NSMutableURLRequest>, StartError> {
    let TaskSpec {
        method,
        url,
        headers,
        deadline_ms,
        body,
        // `host` and `port` are part of the URL. `connect_timeout_ms` is not used, as no event of
        // the platform marks the end of the connect step. The deadline bounds that step too. The
        // compiler does not ask for a field added to `TaskSpec` later.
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
    // An idle bound, reset whenever data arrives.
    request.setTimeoutInterval(f64::from(deadline_ms) / 1_000.0);
    if let Some(body) = body {
        request.setHTTPBody(Some(&lent(body)));
    }
    Ok(request)
}

/// Whether the platform's parse of `sent` gives it back as sent, with no user, password or fragment
/// and with every byte unchanged. Each part is compared as a Foundation string, so no Rust copy of
/// the URL, which can hold a token, is freed unwiped.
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

fn same(read: Option<Retained<NSString>>, expected: Option<&str>) -> bool {
    match (read, expected) {
        (None, None) => true,
        (Some(read), Some(expected)) => text_is(&read, expected),
        _ => false,
    }
}

/// The host, port and path with its query of a URL in the form that `WireRequest::url` writes.
fn parts(url: &str) -> Option<(&str, u16, &str)> {
    let rest = url.strip_prefix("https://")?;
    let slash = rest.find('/')?;
    let (authority, path) = rest.split_at(slash);
    match authority.split_once(':') {
        // `WireRequest::url` never names port 443, so a URL that does is not one it wrote.
        Some((host, port)) => Some((host, port.parse().ok().filter(|&p| p != HTTPS_PORT)?, path)),
        None => Some((authority, HTTPS_PORT, path)),
    }
}

/// The body as data that reads the payload's own bytes. The data owns the body through its
/// deallocator, which drops and so wipes it when the platform releases the data.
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
    // SAFETY: `bytes` points at the `len` bytes of the body's buffer, which the deallocator block
    // owns. They stay allocated and unchanged until the data calls the block, once, when it is
    // freed. The data reads them only before that.
    unsafe {
        NSData::initWithBytesNoCopy_length_deallocator(
            NSData::alloc(),
            bytes,
            len,
            Some(&deallocator),
        )
    }
}
