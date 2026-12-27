//! The half over a portal the test serves on a private bus, over a bus that never answers, and
//! over none.
//!
//! The tests that need `dbus-daemon` (and `setpriv`, which ties it to the test) are ignored by
//! default. Run all on Linux with
//! `cargo test -p framebind-plugin-notifications-desktop --lib -- --include-ignored`.

use std::sync::Arc;
use std::time::Duration;

use framebind_core::plugin::{HALF_FAILED_CODE, PluginError, Writer};
use framebind_plugin_notifications::platform::{
    CLEAR, NoticeEngine, REMOVE, SHOW, testing::LateEnd,
};
use framebind_plugin_notifications::{MAX_NOTIFICATIONS, NotificationId};
use framebind_portal::Bus;
use framebind_portal::notification::testing::{Desktop, desktop, notices};
use framebind_portal::notification::{ConnectionLife, MAX_NOTIFY_CALL_MS};
use framebind_test::plugin::half::{CallTicket, HalfDriver};
use zbus::Address;

use super::{NAME_PREFIX, PortalSurface, SLOTS, drop_panic_payload};
use crate::half::NotificationsHalf;
use crate::taps::Taps;
use crate::taps::tests::unheard_sink;

mod close;
mod fake;
/// The private bus and what else the portal's tests share: `framebind-portal`'s own fixture.
#[path = "../../../../../../crates/framebind-portal/tests/fixture/mod.rs"]
pub(crate) mod fixture;
mod late;
mod notice;
mod orders;
mod posts;
mod removals;
mod session;
mod taps;

use fake::{Adding, FakePortal, Removing};
use fixture::TestBus;

const BOUND: Duration = Duration::from_millis(MAX_NOTIFY_CALL_MS as u64);

/// A bound for a test that waits it out.
const SHORT_MS: u32 = 200;

const HIDDEN: &[u8] = &[0];
/// `ShownUnlessUserHidesContent` with the public title "P".
const UNLESS_HIDDEN: &[u8] = &[1, 1, 1, 0, 0, 0, b'P'];
const SHOWN: &[u8] = &[2];

const SILENT: u8 = 0;
const NORMAL: u8 = 1;
const URGENT: u8 = 2;

/// The engine's answers to a show.
const IS_TAKEN: [u8; 1] = [0];
const IS_OFF: [u8; 1] = [1];

const NO_PORTAL: &str = "org.freedesktop.DBus.Error.ServiceUnknown";
const TURNED_OFF: &str = "org.freedesktop.portal.Error.NotAllowed";

/// The portal's name of a notification.
fn name(id: u32) -> String {
    format!("framebind-notice-test_app-{id}")
}

/// The names of all 24.
fn every_name() -> Vec<String> {
    let mut names: Vec<String> = (0..MAX_NOTIFICATIONS).map(name).collect();
    names.sort();
    names
}

/// The desktop of a half's, with the limits of a real one.
fn desktop_at(address: &Address) -> Desktop {
    Desktop {
        connection_life: ConnectionLife::PerCall,
        ..desktop(Bus::At(address.clone()), "test app")
    }
}

/// As [`desktop_at`], where a call waits 200 ms and a removal is held for 50.
fn hasty_desktop_at(address: &Address) -> Desktop {
    Desktop {
        bound_ms: SHORT_MS,
        hold_ms: SHORT_MS / 4,
        ..desktop_at(address)
    }
}

fn surface_on(desktop: Desktop) -> PortalSurface {
    // The tests' process has no app id, and so no taps.
    let taps = Taps::on(desktop.bus.clone(), None, 0, false, unheard_sink());
    PortalSurface::over(notices(desktop, NAME_PREFIX, drop_panic_payload), taps)
}

fn drive(surface: PortalSurface) -> HalfDriver {
    drive_engine(NoticeEngine::new(|_| surface))
}

fn drive_engine(engine: NoticeEngine<PortalSurface>) -> HalfDriver {
    HalfDriver::new(Arc::new(NotificationsHalf::over(Some(engine))))
}

fn driver(address: &Address) -> HalfDriver {
    drive(surface_on(desktop_at(address)))
}

fn hasty_driver(address: &Address) -> HalfDriver {
    drive(surface_on(hasty_desktop_at(address)))
}

/// A bus with a portal on it, and the half.
fn served() -> (TestBus, FakePortal, HalfDriver) {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let driver = driver(&bus.address);
    (bus, portal, driver)
}

/// A show of `id` with the text "B" and the place 7.
fn content(id: u32, title: &str, importance: u8, lock_screen: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u8(1).u32(id);
    w.str("default").none().u8(importance);
    w.str(title).some().str("B").u32(7);
    let mut payload = w.finish();
    payload.extend_from_slice(lock_screen);
    payload
}

fn show(driver: &HalfDriver, id: u32, title: &str) -> CallTicket {
    driver.call(SHOW, content(id, title, NORMAL, SHOWN))
}

/// Posts a show and leaves its answer waiting for the interval.
fn post(driver: &HalfDriver, id: u32, title: &str) -> CallTicket {
    let show = show(driver, id, title);
    driver.wait_for_calls();
    show
}

fn remove(driver: &HalfDriver, id: u32) -> CallTicket {
    driver.call(REMOVE, id.to_le_bytes().to_vec())
}

fn clear(driver: &HalfDriver) -> CallTicket {
    driver.call(CLEAR, Vec::new())
}

/// The names of the removals that the portal got since the last look, sorted.
fn take_removed(portal: &FakePortal) -> Vec<String> {
    let removed = portal.with(|desk| std::mem::take(&mut desk.removed));
    let mut names: Vec<String> = removed.into_iter().map(|got| got.name).collect();
    names.sort();
    names
}

fn is_failed(answer: &Result<Vec<u8>, PluginError>) -> bool {
    matches!(answer, Err(PluginError::Plugin { code, .. }) if *code == HALF_FAILED_CODE)
}

#[test]
fn the_start_of_a_name_never_changes() {
    // What an earlier version of the app left on screen is found by it alone.
    assert_eq!(NAME_PREFIX, "framebind-notice");
}
