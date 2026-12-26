//! The half's constants, its answers where it has no live statuses, and the crate's no-logging
//! scan. What a notification holds has its tests in `portal_notice`, and the portal in `portal`.

use std::sync::Arc;

use framebind_core::plugin::{PlatformHalf, PluginError};
use framebind_plugin_live_update::CHANNEL;
use framebind_plugin_live_update::platform::{ACCESS, END_ALL};
use framebind_test::free_spy::FreeSpy;
use framebind_test::plugin::half::HalfDriver;

use crate::half::LiveUpdateHalf;

mod logging;

/// Lets a test see a block that is freed with a text in it.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = LiveUpdateHalf::new();
    assert_eq!(half.channel().name(), CHANNEL.name());
    assert!(half.channel().is_sensitive());
    assert_eq!(half.channel().message_limit(), CHANNEL.message_limit());
    assert_eq!(half.concurrency(), 1, "an end never passes a show");
}

/// Checks that every call to `half` is answered `Missing`.
fn assert_unavailable(half: LiveUpdateHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    for method in [ACCESS, END_ALL, END_ALL + 1] {
        let answer = driver.call(method, Vec::new()).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.close();
    driver.wait_for_hooks();
}

#[test]
fn a_half_with_no_surface_is_missing() {
    assert_unavailable(LiveUpdateHalf::with_surface(None));
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[test]
fn on_other_systems_every_call_is_missing() {
    assert_unavailable(LiveUpdateHalf::new());
}
