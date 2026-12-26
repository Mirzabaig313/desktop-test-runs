//! The half over a portal the test serves on a private bus, over a bus that never answers, and
//! over none.
//!
//! The tests that need `dbus-daemon` (and `setpriv`, which ties it to the test) are ignored by
//! default. Run all on Linux with
//! `cargo test -p framebind-plugin-live-update-desktop --lib -- --include-ignored`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use framebind_core::plugin::{PluginError, Writer};
use framebind_plugin_live_update::platform::{
    ACCESS, END, END_ALL, LiveSurface, OPEN_PROMOTION_SETTINGS, REQUEST_NOTIFICATIONS, SHOW,
};
use framebind_portal::Bus;
use framebind_test::plugin::half::{CallTicket, HalfDriver};
use zbus::Address;

use super::{
    MAX_NAME_BYTES, MAX_NOTIFY_CALL_MS, PortalSurface, REMOVAL_HOLD_MS, app_name, is_plasma,
};
use crate::half::LiveUpdateHalf;

mod connection;
mod fake;
/// The private bus and what else the portal's tests share: `framebind-portal`'s own fixture.
#[path = "../../../../../../crates/framebind-portal/tests/fixture/mod.rs"]
pub(super) mod fixture;
mod late;

use fake::{FakePortal, Notification, Serving};
use fixture::{SilentBus, TestBus, TestFolder, addresses_of_no_bus, wait_closed};

const BOUND: Duration = Duration::from_millis(MAX_NOTIFY_CALL_MS as u64);

/// A bound for a test that waits it out.
const SHORT_MS: u32 = 200;

const HIDDEN: &[u8] = &[0];
/// `ShownUnlessUserHidesContent` with the public title "P".
const UNLESS_HIDDEN: &[u8] = &[1, 1, 1, 0, 0, 0, b'P'];
const SHOWN: &[u8] = &[2];

/// The engine's answers to a show: shown, or notifications are off; no promotion on this system.
const IS_SHOWN: [u8; 2] = [0, 3];
const IS_OFF: [u8; 2] = [1, 3];

/// The portal's name of a slot's notification.
fn id(slot: usize) -> String {
    format!("framebind-live-update-test_app-{slot}")
}

fn surface(address: &Address) -> PortalSurface {
    stacking_surface(address, false)
}

/// A surface that knows its portal to put posts beside each other, or not.
fn stacking_surface(address: &Address, stacks_posts: bool) -> PortalSurface {
    let bus = Bus::At(address.clone());
    PortalSurface::on(bus, stacks_posts, "test app", REMOVAL_HOLD_MS)
}

fn drive(surface: PortalSurface) -> HalfDriver {
    let on_close = surface.on_close();
    HalfDriver::new(Arc::new(LiveUpdateHalf::with_surface(Some((
        surface, on_close,
    )))))
}

fn driver(address: &Address) -> HalfDriver {
    drive(surface(address))
}

/// A half whose calls wait `bound_ms` for the portal.
fn driver_within(address: &Address, bound_ms: u32) -> HalfDriver {
    // A removal is held back for a part of the bound.
    let bus = Bus::At(address.clone());
    let mut surface = PortalSurface::on(bus, false, "test app", bound_ms / 4);
    surface.bound_ms = bound_ms;
    drive(surface)
}

/// A bus with a portal on it, and the half.
fn served() -> (TestBus, FakePortal, HalfDriver) {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let driver = driver(&bus.address);
    (bus, portal, driver)
}

/// A show of live update `id` with every field.
fn content(id: u32, title: &str, lock_screen: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(id).str(title).some().str("B").some().str("C");
    w.u8(2).u32(40).u32(100).some().u32(5_000);
    let mut payload = w.finish();
    payload.extend_from_slice(lock_screen);
    payload.extend_from_slice(&120_000_u32.to_le_bytes());
    payload
}

fn show(driver: &HalfDriver, id: u32, title: &str) -> CallTicket {
    driver.call(SHOW, content(id, title, SHOWN))
}

/// Posts a show and leaves its answer waiting for the interval.
fn post(driver: &HalfDriver, id: u32, title: &str) -> CallTicket {
    let show = show(driver, id, title);
    driver.wait_for_calls();
    show
}

fn end(driver: &HalfDriver, id: u32) -> CallTicket {
    driver.call(END, id.to_le_bytes().to_vec())
}

fn end_all(driver: &HalfDriver) -> CallTicket {
    driver.call(END_ALL, Vec::new())
}

fn failed() -> Result<Vec<u8>, PluginError> {
    Err(super::failed())
}

fn keys(pairs: &[(&str, &str)]) -> Notification {
    let pairs = pairs.iter();
    pairs
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn the_other_calls_say_what_linux_has() {
    let folder = TestFolder::new("answers");
    let [address, ..] = addresses_of_no_bus(&folder);
    let driver = driver(&address);
    // Notifications, no promotion, no version of the system's.
    let access = Ok(vec![1, 2, 0, 0, 0, 0]);
    assert_eq!(driver.call(ACCESS, Vec::new()).answer(), access);
    let asked = driver.call(REQUEST_NOTIFICATIONS, Vec::new());
    assert_eq!(asked.answer(), access);
    let opened = driver.call(OPEN_PROMOTION_SETTINGS, Vec::new());
    assert_eq!(opened.answer(), Ok(vec![0]));
    assert!(!surface(&address).keeps_off_lock_screen(), "it is a hint");
}

#[test]
fn plasma_is_known_by_its_name() {
    for (desktop, is_so) in [
        ("KDE", true),
        ("ubuntu:kde", true),
        ("GNOME", false),
        ("KDEish:XFCE", false),
        ("", false),
    ] {
        assert_eq!(is_plasma(desktop), is_so, "{desktop}");
    }
}

#[test]
fn a_name_is_safe_and_the_apps_own() {
    let long = "é".repeat(200);
    for (app_id, program, name) in [
        (Some("org.example.App"), "app", "org.example.App"),
        (None, "app-1.2_x", "app-1.2_x"),
        (None, "my app:é", "my_app__"),
        (None, "app (deleted)", "app"),
        (None, &long, &"_".repeat(MAX_NAME_BYTES)),
        (None, "", ""),
    ] {
        assert_eq!(app_name(app_id, program), name, "{program}");
    }
    let own = PortalSurface::new();
    assert!(!own.program.is_empty(), "the test's program has a name");
}

#[test]
fn no_bus_is_notifications_off() {
    let folder = TestFolder::new("no-bus");
    for address in addresses_of_no_bus(&folder) {
        let driver = driver(&address);
        let shown = show(&driver, 1, "T");
        let ended = end_all(&driver);
        assert_eq!(shown.answer(), Ok(IS_OFF.to_vec()), "{address}");
        assert_eq!(ended.answer(), Ok(Vec::new()), "nothing is on screen");
    }
    assert!(!folder.0.join("made").exists(), "no address's program runs");
}

#[test]
fn a_silent_bus_fails_in_time() {
    let bus = SilentBus::new();
    let driver = driver(&bus.address);
    let begun = Instant::now();
    assert_eq!(end_all(&driver).answer(), failed());
    assert!(begun.elapsed() >= BOUND);
    wait_closed(bus.wait_taken());
}

#[test]
fn a_close_returns_while_the_bus_is_silent() {
    let bus = SilentBus::new();
    let driver = driver(&bus.address);
    let begun = Instant::now();
    let _show = show(&driver, 1, "T");
    let taken = bus.wait_taken();
    driver.close();
    driver.wait_for_hooks();
    assert!(begun.elapsed() < BOUND, "it did not wait the call out");
    driver.wait_for_calls();
    wait_closed(taken);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_post_holds_what_its_mode_allows() {
    let (_bus, portal, driver) = served();
    let (title, body) = (("title", "\"T\""), ("body", "\"B\""));
    let normal = ("priority", "\"normal\"");
    let hide = ("display-hint", r#"["hide-on-lock-screen"]"#);
    let hide_content = ("display-hint", r#"["hide-content-on-lock-screen"]"#);
    for (id, lock_screen, posted) in [
        (1, HIDDEN, keys(&[title, normal, hide])),
        (2, UNLESS_HIDDEN, keys(&[title, body, normal, hide_content])),
        (3, SHOWN, keys(&[title, body, normal])),
    ] {
        let _show = driver.call(SHOW, content(id, "T", lock_screen));
        driver.wait_for_calls();
        let added = portal.with(|desk| desk.added.pop().expect("a post").1);
        assert_eq!(added, posted, "{lock_screen:?}");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_live_update_is_one_notification() {
    let (_bus, portal, driver) = served();
    let first = show(&driver, 7, "first").answer();
    assert_eq!(first, Ok(IS_SHOWN.to_vec()));
    let swept = portal.with(|desk| std::mem::take(&mut desk.removed));
    // The engine asks for them once more a second later.
    assert_eq!(swept[..4], [0, 1, 2, 3].map(id), "what a run left");
    let _update = post(&driver, 7, "second");
    let _other = post(&driver, 8, "other");
    assert_eq!(portal.titles(), ["\"second\"", "\"other\""]);
    let added = portal.with(|desk| {
        let added = desk.added.iter();
        let named = added.map(|(id, keys)| (id.clone(), keys["priority"].clone()));
        named.collect::<Vec<_>>()
    });
    let (normal, low) = ("\"normal\"".to_owned(), "\"low\"".to_owned());
    // A banner for the first show alone.
    assert_eq!(
        added,
        [(id(0), normal.clone()), (id(0), low), (id(1), normal)]
    );
    assert_eq!(end(&driver, 7).answer(), Ok(Vec::new()));
    assert_eq!(portal.titles(), ["\"other\""]);
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_end_all_behind_a_slow_show_leaves_nothing() {
    let (_bus, portal, driver) = served();
    portal.with(|desk| desk.adding = Serving::Held);
    let _show = show(&driver, 1, "T");
    portal.wait_until("the show is posted", |desk| !desk.added.is_empty());
    let ended = end_all(&driver);
    portal.land();
    assert_eq!(ended.answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_of_version_1_gets_no_hint() {
    let (_bus, portal, driver) = served();
    portal.with(|desk| desk.version = 1);
    let _show = driver.call(SHOW, content(1, "T", HIDDEN));
    driver.wait_for_calls();
    let shown = portal.with(|desk| desk.shown[0].keys.clone());
    let posted = keys(&[("title", "\"T\""), ("priority", "\"normal\"")]);
    assert_eq!(shown, posted);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_hint_is_left_out_for_version_1_only() {
    let (_bus, portal, driver) = served();
    let invalid = "org.freedesktop.portal.Error.InvalidArgument";
    portal.with(|desk| desk.adding = Serving::Error(invalid));
    let shown = driver.call(SHOW, content(1, "T", HIDDEN));
    assert_eq!(shown.answer(), failed());
    portal.with(|desk| {
        assert_eq!(desk.added.len(), 1);
        assert!(desk.added[0].1.contains_key("display-hint"));
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_that_refuses_is_notifications_off() {
    let (_bus, portal, driver) = served();
    for name in [
        "org.freedesktop.portal.Error.NotAllowed",
        "org.freedesktop.DBus.Error.AccessDenied",
        "org.freedesktop.DBus.Error.UnknownInterface",
        "org.freedesktop.DBus.Error.UnknownMethod",
    ] {
        portal.with(|desk| {
            desk.adding = Serving::Error(name);
            desk.removing = Serving::Error(name);
        });
        let shown = show(&driver, 1, "T");
        let ended = end_all(&driver);
        assert_eq!(shown.answer(), Ok(IS_OFF.to_vec()), "{name}");
        assert_eq!(ended.answer(), Ok(Vec::new()), "nothing is on screen");
    }
    portal.with(|desk| desk.adding = Serving::Error("org.example.Error"));
    assert_eq!(show(&driver, 1, "T").answer(), failed());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_that_cannot_start_may_have_left_one() {
    for name in [
        "org.freedesktop.DBus.Error.Spawn.ChildExited",
        "org.freedesktop.systemd1.UnitMasked",
    ] {
        let (_bus, portal, driver) = served();
        portal.with(|desk| desk.removing = Serving::Error(name));
        assert_eq!(end_all(&driver).answer(), failed(), "{name}");
        portal.with(|desk| {
            desk.removing = Serving::AtOnce;
            desk.adding = Serving::Error(name);
        });
        assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
        assert_eq!(show(&driver, 1, "T").answer(), Ok(IS_OFF.to_vec()));
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn no_portal_is_notifications_off() {
    let bus = TestBus::start();
    let driver = driver(&bus.address);
    let shown = show(&driver, 1, "T");
    let ended = end_all(&driver);
    assert_eq!(shown.answer(), Ok(IS_OFF.to_vec()));
    assert_eq!(ended.answer(), Ok(Vec::new()));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_portal_that_stacks_posts_keeps_none() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    portal.with(|desk| desk.stacks = true);
    let driver = drive(stacking_surface(&bus.address, true));
    for title in ["first", "second", "third"] {
        let _show = post(&driver, 1, title);
        assert_eq!(portal.titles(), [format!("\"{title}\"")]);
    }
    portal.with(|desk| {
        // Plasma keeps an expired notification in its history, unless it is of low priority.
        let mut added = desk.added.iter();
        assert!(added.all(|(_, keys)| keys["priority"] == "\"low\""));
    });
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
}
