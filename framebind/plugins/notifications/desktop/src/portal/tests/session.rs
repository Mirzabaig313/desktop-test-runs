//! The half as an app has it, on a session bus of the test's, and beside the Live Updates half of
//! the same app.

use std::process::Command;

use framebind_plugin_live_update::platform as live;
use framebind_plugin_live_update_desktop::LiveUpdateHalf;

use super::fixture::Peer;
use super::*;

/// Set in the process that plays the app.
pub(super) const APP: &str = "FRAMEBIND_NOTICE_TEST_APP";

/// Whether this process plays the app of a test ([`run_app`]).
pub(super) fn is_app() -> bool {
    std::env::var_os(APP).is_some()
}

/// Runs `test`, named by its whole path, in a process of its own, as an app in a session of the
/// desktop `desktop` on the bus at `address`: its exit code.
pub(super) fn run_app(test: &str, address: &Address, desktop: &str) -> Option<i32> {
    let output = Command::new("timeout")
        .args(["--kill-after=5", "60"])
        .arg(std::env::current_exe().expect("this test's program"))
        .args(["--exact", "--include-ignored", test])
        .env(APP, "1")
        .env("DBUS_SESSION_BUS_ADDRESS", address.to_string())
        .env("XDG_CURRENT_DESKTOP", desktop)
        .output()
        .expect("the app runs");
    let shown = String::from_utf8_lossy(&output.stdout);
    let code = output.status.code();
    assert_ne!(code, Some(101), "the app failed: {shown}");
    code
}

/// A show of live update `id`.
fn show_live(driver: &HalfDriver, id: u32, title: &str) -> CallTicket {
    let mut w = Writer::new();
    w.u32(id).str(title).none().none();
    w.u8(0).none().u8(0).u32(120_000);
    let show = driver.call(live::SHOW, w.finish());
    driver.wait_for_calls();
    show
}

/// The app: both halves, made as an app makes them, over the session's portal.
fn show_and_clear_beside_live_updates() {
    let is_plasma = std::env::var("XDG_CURRENT_DESKTOP").expect("set") == "KDE";
    let address = Address::session().expect("the test's bus");
    let portal = FakePortal::serve_as(&address, 2, is_plasma);
    let notices = HalfDriver::new(Arc::new(NotificationsHalf::new()));
    let live_updates = HalfDriver::new(Arc::new(LiveUpdateHalf::new()));
    // As a host does: after the app made its halves.
    framebind_portal::set_app_id("org.example.App").expect("the first");

    let _live = show_live(&live_updates, 1, "live");
    let earlier = portal.with(|desk| desk.callers.len());
    let _shows = [0, 1, 2, 3].map(|id| post(&notices, id, "notice"));
    assert_eq!(portal.titles().len(), 5);
    let callers = portal.with(|desk| desk.callers.split_off(earlier));
    let peer = Peer::join_at(&address);
    assert_eq!(peer.count_left(&callers), 0, "none stays for what shows");
    let is_ours = |name: &String| name.starts_with("framebind-notice-org.example.App-");
    assert_eq!(clear(&notices).answer(), Ok(Vec::new()));
    assert_eq!(portal.titles(), ["live"]);
    portal.wait_until("the clear's second removal", |desk| {
        let removed = desk.removed.iter();
        removed.filter(|got| is_ours(&got.name)).count() >= 2 * SLOTS
    });
    assert_eq!(portal.titles(), ["live"], "none of it was the other's");

    let _shows = [0, 23].map(|id| post(&notices, id, "notice"));
    portal.with(|desk| desk.removed.clear());
    let ended = live_updates.call(live::END_ALL, Vec::new());
    assert_eq!(ended.answer(), Ok(Vec::new()));
    portal.wait_until("the end's second removal", |desk| desk.removed.len() >= 8);
    let screen = portal.screen();
    assert_eq!(screen.len(), 2, "only the live update went: {screen:?}");
    assert!(screen.iter().all(|(name, _)| is_ours(name)));
    portal.with(|desk| {
        // The half finds out by itself that it is on Plasma.
        let priority = if is_plasma {
            "s \"low\""
        } else {
            "s \"normal\""
        };
        let ours = desk.added.iter().filter(|got| is_ours(&got.name));
        assert!(ours.clone().count() == 6 && desk.added.len() == 7);
        assert!(ours.into_iter().all(|got| got.keys["priority"] == priority));
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_clear_and_an_end_all_leave_each_other_alone() {
    if is_app() {
        return show_and_clear_beside_live_updates();
    }
    for desktop in ["GNOME", "KDE"] {
        let bus = TestBus::start();
        let test = "portal::tests::session::a_clear_and_an_end_all_leave_each_other_alone";
        assert_eq!(run_app(test, &bus.address, desktop), Some(0), "{desktop}");
    }
}
