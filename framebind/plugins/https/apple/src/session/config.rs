//! The session's configuration (design 4.1) and its read-back, and the delegate's queue.

use framebind_plugin_https::MAX_DEADLINE_MS;
use objc2::rc::Retained;
use objc2_foundation::{
    NSHTTPCookieAcceptPolicy, NSOperationQueue, NSURLRequestCachePolicy, NSURLSessionConfiguration,
    ns_string,
};

/// The ephemeral configuration with no cookie store, URL cache or credential store, at most
/// `concurrency` connections per host, and the framework's largest deadline as the session's
/// idle bound and as the backstop of a task whose cancel never comes. `defaultSessionConfiguration`, which uses the shared stores,
/// is never used; `protocolClasses` is left as the configuration gives it, so a class an app
/// registers with `NSURLProtocol` does not reach the session.
pub(super) fn configuration(concurrency: usize) -> Retained<NSURLSessionConfiguration> {
    let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    // The ephemeral defaults are private stores in memory, not nil: nil turns each off.
    config.setHTTPCookieStorage(None);
    config.setHTTPShouldSetCookies(false);
    config.setHTTPCookieAcceptPolicy(NSHTTPCookieAcceptPolicy::Never);
    config.setURLCache(None);
    config.setRequestCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);
    config.setURLCredentialStorage(None);
    // The pool runs at most `concurrency` calls, so as many connections serve them.
    config.setHTTPMaximumConnectionsPerHost(isize::try_from(concurrency).unwrap_or(isize::MAX));
    // The request's own `timeoutInterval` (its deadline) is its idle bound: the session's
    // default, 60 s, would cut a longer deadline.
    config.setTimeoutIntervalForRequest(f64::from(MAX_DEADLINE_MS) / 1_000.0);
    config.setTimeoutIntervalForResource(f64::from(MAX_DEADLINE_MS) / 1_000.0);
    // Offline fails at once instead of waiting.
    config.setWaitsForConnectivity(false);
    config
}

/// Whether the session's cookie store, URL cache or credential store reads back other than
/// nil: the half then answers code 7 instead of sending.
pub(super) fn holds_stores(config: &NSURLSessionConfiguration) -> bool {
    config.HTTPCookieStorage().is_some()
        || config.URLCache().is_some()
        || config.URLCredentialStorage().is_some()
}

/// The delegate's queue: serial, so the callbacks of a task come in order, named
/// `framebind-https`.
pub(super) fn delegate_queue() -> Retained<NSOperationQueue> {
    let queue = NSOperationQueue::new();
    queue.setMaxConcurrentOperationCount(1);
    queue.setName(Some(ns_string!("framebind-https")));
    queue
}
