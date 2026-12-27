//! The half's constants, its answers where it has no notifications, and the crate's no-logging
//! scan. What a notification holds and does on the portal has its tests in `portal`.

use std::sync::Arc;

use framebind_core::plugin::{PlatformHalf, PluginError};
use framebind_plugin_notifications::CHANNEL;
use framebind_plugin_notifications::platform::{ABILITIES, CLEAR};
use framebind_test::free_spy::FreeSpy;
use framebind_test::plugin::half::HalfDriver;

use crate::half::NotificationsHalf;

mod logging;

/// Lets a test see a block that is freed with a text in it.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = NotificationsHalf::new();
    assert_eq!(half.channel().name(), CHANNEL.name());
    assert!(half.channel().is_sensitive());
    assert_eq!(half.channel().message_limit(), CHANNEL.message_limit());
    assert_eq!(half.concurrency(), 1, "a clear never passes a show");
}

/// Checks that every call to `half` is answered `Missing`.
fn assert_unavailable(half: NotificationsHalf) {
    let driver = HalfDriver::new(Arc::new(half));
    for method in [CLEAR, ABILITIES, ABILITIES + 1] {
        let answer = driver.call(method, Vec::new()).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.close();
    driver.wait_for_hooks();
}

#[test]
fn a_half_with_no_engine_is_missing() {
    assert_unavailable(NotificationsHalf::over(None));
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[test]
fn on_other_systems_every_call_is_missing() {
    assert_unavailable(NotificationsHalf::new());
}
