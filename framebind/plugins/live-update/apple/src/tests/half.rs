//! The half itself: its channel, its order, and what it is with no system.

use std::sync::Arc;

use framebind_core::plugin::{HalfCall, HalfReply, PlatformHalf, PluginError};
use framebind_notice_center::testing::{FakeCenter, FakeNotice};
use framebind_plugin_live_update::CHANNEL;
use framebind_plugin_live_update::platform::{ACCESS, END_ALL, SHOW};
use framebind_test::plugin::half::HalfDriver;

use super::{SHOWN, end_all, full, post, surface};
use crate::half::LiveUpdateHalf;
use crate::tests::LONG;

#[test]
fn the_channel_is_the_rust_halfs() {
    let half = LiveUpdateHalf::new();
    assert_eq!(half.channel().name(), CHANNEL.name());
    assert!(half.channel().is_sensitive());
    assert_eq!(half.channel().message_limit(), CHANNEL.message_limit());
    assert_eq!(half.concurrency(), 1, "an end never passes a show");
}

#[test]
fn a_half_with_no_system_is_missing() {
    let driver = HalfDriver::new(Arc::new(LiveUpdateHalf::with_surface(None)));
    assert_eq!(
        driver.call(ACCESS, Vec::new()).answer(),
        Err(PluginError::Missing)
    );
    assert_eq!(end_all(&driver).answer(), Err(PluginError::Missing));
    driver.close();
    driver.wait_for_hooks();
}

/// A test program has no bundle identifier, so on a Mac too the real half asks the system nothing.
#[test]
fn the_real_half_is_missing_here() {
    let driver = HalfDriver::new(Arc::new(LiveUpdateHalf::new()));
    let show = driver.call(SHOW, full(1, SHOWN));
    assert_eq!(show.answer(), Err(PluginError::Missing));
    let ended = end_all(&driver).answer();
    if cfg!(target_vendor = "apple") {
        assert_eq!(ended, Ok(Vec::new()), "nothing is on screen");
    } else {
        assert_eq!(ended, Err(PluginError::Missing));
    }
}

#[test]
fn a_close_and_a_drop_are_told_at_once() {
    let center = Arc::new(FakeCenter::new());
    for closes in [true, false] {
        let surface = surface(&center, None, LONG);
        let notices = Arc::clone(&surface.notices);
        let half = LiveUpdateHalf::with_surface(Some(surface));
        assert!(!notices.is_closing());
        if closes {
            half.close();
        } else {
            drop(half);
        }
        assert!(notices.is_closing());
    }
}

/// The host hands an end that no thread took to the half at its close, with no call. What an earlier
/// run left goes with it.
#[test]
fn an_end_that_waits_at_the_close_is_made() {
    let center = Arc::new(FakeCenter::with(|state| {
        state
            .list
            .push(FakeNotice::named("dev.framebind.live_update.3"));
    }));
    let half = LiveUpdateHalf::with_surface(Some(surface(&center, None, LONG)));
    let reply = HalfReply::new(1, true, Arc::default(), Arc::new(|_, _| {}));
    half.unrun(HalfCall::new(1, END_ALL, true, Vec::new(), reply));
    half.close();
    center.wait_until(|state| state.list.is_empty());
}

#[test]
fn debug_shows_counts_only() {
    let center = Arc::new(FakeCenter::new());
    let half = Arc::new(LiveUpdateHalf::with_surface(Some(surface(
        &center, None, LONG,
    ))));
    let driver = HalfDriver::new(Arc::clone(&half) as _);
    let _show = post(&driver, full(1, SHOWN));
    let shown = format!("{half:?}");
    assert!(shown.contains("live: 1"), "{shown}");
    assert!(
        !shown.contains("\"T\"") && !shown.contains("title"),
        "{shown}"
    );
}
