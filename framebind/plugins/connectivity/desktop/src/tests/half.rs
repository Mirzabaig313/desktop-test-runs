//! The half's channel and constants, and its answers where the crate has no source.

use std::sync::Arc;

use framebind_core::plugin::{PlatformHalf, PluginError};
use framebind_plugin_connectivity::CHANNEL;
use framebind_plugin_connectivity::platform::STATE;
use framebind_test::plugin::half::HalfDriver;

use crate::half::ConnectivityHalf;

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = ConnectivityHalf::new();
    let channel = half.channel();
    assert_eq!(channel.name(), CHANNEL.name());
    assert_eq!(channel.is_sensitive(), CHANNEL.is_sensitive());
    assert_eq!(channel.message_limit(), CHANNEL.message_limit());
    assert_eq!(half.concurrency(), 1);
}

/// Checks that every call to `half` is answered `Missing` and that it sends nothing.
fn assert_unavailable(half: ConnectivityHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    let log = driver.listen();
    for (method, payload) in [(STATE, vec![]), (STATE, vec![0]), (STATE + 1, vec![])] {
        let answer = driver.call(method, payload).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.unlisten();
    driver.close();
    driver.wait_for_hooks();
    assert_eq!(log.take(), Vec::new());
}

#[test]
fn a_half_with_no_source_answers_missing() {
    assert_unavailable(ConnectivityHalf::with_source(None));
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[test]
fn off_family_every_call_is_missing() {
    assert_unavailable(ConnectivityHalf::new());
}

#[test]
fn debug_says_only_whether_it_watches() {
    let shown = format!("{:?}", ConnectivityHalf::new());
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    assert!(shown.contains("watching: false"), "{shown}");
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    assert_eq!(shown, "ConnectivityHalf { engine: None }");
}
