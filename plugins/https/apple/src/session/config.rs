use framebind_plugin_https::MAX_DEADLINE_MS;
use objc2::rc::Retained;
use objc2_foundation::{
    NSHTTPCookieAcceptPolicy, NSOperationQueue, NSURLRequestCachePolicy, NSURLSessionConfiguration,
    ns_string,
};

/// An ephemeral configuration with no cookie store, URL cache or credential store.
/// `defaultSessionConfiguration` would use the shared stores. `protocolClasses` is left as it is,
/// so a class an app registers with `NSURLProtocol` does not reach the session.
pub(super) fn configuration(concurrency: usize) -> Retained<NSURLSessionConfiguration> {
    let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
    // The ephemeral defaults are private stores in memory. Nil turns each off.
    config.setHTTPCookieStorage(None);
    config.setHTTPShouldSetCookies(false);
    config.setHTTPCookieAcceptPolicy(NSHTTPCookieAcceptPolicy::Never);
    config.setURLCache(None);
    config.setRequestCachePolicy(NSURLRequestCachePolicy::ReloadIgnoringLocalCacheData);
    config.setURLCredentialStorage(None);
    // The pool runs at most `concurrency` calls.
    config.setHTTPMaximumConnectionsPerHost(isize::try_from(concurrency).unwrap_or(isize::MAX));
    // The request's own `timeoutInterval` is its idle bound. The session's default, 60 s, would cut
    // a longer deadline.
    config.setTimeoutIntervalForRequest(f64::from(MAX_DEADLINE_MS) / 1_000.0);
    config.setTimeoutIntervalForResource(f64::from(MAX_DEADLINE_MS) / 1_000.0);
    // Offline fails at once instead of waiting.
    config.setWaitsForConnectivity(false);
    config
}

/// Whether the session's cookie store, URL cache or credential store reads back other than nil. The
/// half then refuses to send.
pub(super) fn holds_stores(config: &NSURLSessionConfiguration) -> bool {
    config.HTTPCookieStorage().is_some()
        || config.URLCache().is_some()
        || config.URLCredentialStorage().is_some()
}

/// Serial, so that the callbacks of a task come in order.
pub(super) fn delegate_queue() -> Retained<NSOperationQueue> {
    let queue = NSOperationQueue::new();
    queue.setMaxConcurrentOperationCount(1);
    queue.setName(Some(ns_string!("framebind-https")));
    queue
}
