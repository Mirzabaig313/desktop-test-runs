//! The half itself: its channel, its order, and what it is with no notification center.

use std::sync::Arc;

use framebind_core::plugin::{PlatformHalf, PluginError};
use framebind_notice_center::testing::FakeCenter;
use framebind_plugin_notifications::CHANNEL;
use framebind_plugin_notifications::platform::{ABILITIES, CLEAR, NoticeEngine, SHOW};
use framebind_test::plugin::half::HalfDriver;

use super::{Content, DONE, LONG, surface};
use crate::half::NotificationsHalf;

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
    let show = Content::new(1, "T").show();
    for (method, payload) in [
        (SHOW, show),
        (CLEAR, Vec::new()),
        (ABILITIES, Vec::new()),
        (ABILITIES + 1, Vec::new()),
    ] {
        let answer = driver.call(method, payload).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    driver.close();
    driver.wait_for_hooks();
}

#[test]
fn a_half_with_no_engine_is_missing() {
    assert_unavailable(NotificationsHalf::over(None));
}

/// A test program has no bundle identifier, so on a Mac too the real half asks the system nothing.
#[test]
fn the_real_half_is_missing_here() {
    assert_unavailable(NotificationsHalf::new());
}

/// A half over a fake center, with a clock that runs.
fn real_half(center: &Arc<FakeCenter>) -> Arc<NotificationsHalf> {
    let engine = NoticeEngine::new(|taps| surface(center, LONG, taps));
    Arc::new(NotificationsHalf::over(Some(engine)))
}

/// Each hook of the half's reaches its engine: what waited in the host's queue is made too.
#[test]
fn every_hook_is_the_engines() {
    let center = Arc::new(FakeCenter::new());
    let half = real_half(&center);
    let driver = HalfDriver::new(Arc::clone(&half) as _);
    let show = driver.call(SHOW, Content::new(1, "T").show());
    driver.wait_for_calls();
    let log = driver.listen();
    driver.wait_for_hooks();
    center.tap(&center.read(|state| state.list[0].clone()));
    assert_eq!(log.take().len(), 1);
    driver.unlisten();
    driver.cancel(&show);
    assert_eq!(driver.call(CLEAR, Vec::new()).answer(), DONE);
    assert!(center.read(|state| state.list.is_empty()));
    driver.close();
    driver.wait_for_hooks();
}

#[test]
fn a_queued_clear_reaches_the_engine() {
    let center = Arc::new(FakeCenter::new());
    let half = real_half(&center);
    let driver = HalfDriver::new(Arc::clone(&half) as _);
    let _show = driver.call(SHOW, Content::new(1, "T").show());
    driver.wait_for_calls();
    center.read(|state| {
        state.holds = Some(framebind_notice_center::testing::Asked::Status);
    });
    let asked = center.read(|state| state.asked.len());
    let _waiting = driver.call(SHOW, Content::new(2, "U").show());
    center.wait_until(|state| {
        state.asked[asked..].contains(&framebind_notice_center::testing::Asked::Status)
    });
    let _clear = driver.call(CLEAR, Vec::new());
    driver.close();
    center.wait_until(|state| state.list.is_empty());
    center.release();
}

#[test]
fn debug_shows_counts_only() {
    let center = Arc::new(FakeCenter::new());
    let half = real_half(&center);
    let driver = HalfDriver::new(Arc::clone(&half) as _);
    let _show = driver.call(SHOW, Content::new(1, "Secret title").show());
    driver.wait_for_calls();
    for printed in [format!("{half:?}"), format!("{center:?}")] {
        assert!(!printed.contains("Secret"), "{printed}");
    }
}
