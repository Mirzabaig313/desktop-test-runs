//! What lands after its show or its end: an overtaken post, one whose show gave up on it, and the
//! close beside both.

use std::time::Instant;

use super::fixture::Peer;
use super::{
    BOUND, FakePortal, IS_SHOWN, SHORT_MS, Serving, TestBus, drive, driver_within, end, end_all,
    failed, id, post, served, show, surface,
};

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_post_that_an_end_overtook_is_removed() {
    let (_bus, portal, driver) = served();
    portal.with(|desk| desk.adding = Serving::Overtaken);
    let shown = show(&driver, 1, "T");
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert_eq!(shown.answer(), Ok(IS_SHOWN.to_vec()));
    portal.land();
    assert_eq!(portal.titles().len(), 1, "it came after the end");
    portal.wait_until("no further call is needed", |desk| desk.shown.is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_post_that_lands_late_is_removed() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let driver = driver_within(&bus.address, SHORT_MS);
    portal.with(|desk| desk.adding = Serving::Held);
    assert_eq!(show(&driver, 1, "T").answer(), failed());
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    // The sweep, the failed show's removal and its second, and the end-all's and its second.
    let is_quiet = |removed: &[String]| removed.iter().filter(|name| **name == id(3)).count() >= 3;
    portal.wait_until("every other removal was made", |desk| {
        is_quiet(&desk.removed)
    });
    let removals = portal.with(|desk| {
        desk.removing = Serving::Held;
        desk.removed.len()
    });
    portal.land();
    assert_eq!(portal.titles().len(), 1, "it landed after them all");
    portal.wait_until("the engine is told", |desk| desk.removed.len() > removals);
    // The post counts as on screen: with no portal there its removal has failed, and is made again.
    let screen = portal.leave();
    let portal = FakePortal::serve_again(&bus.address, screen);
    portal.wait_until("the late post is removed", |desk| desk.shown.is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_slot_waits_for_one_answer_at_most() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let driver = driver_within(&bus.address, SHORT_MS);
    assert_eq!(show(&driver, 1, "first").answer(), Ok(IS_SHOWN.to_vec()));
    portal.with(|desk| desk.adding = Serving::Held);
    assert_eq!(show(&driver, 1, "late").answer(), failed());
    assert_eq!(show(&driver, 1, "refused").answer(), failed());
    assert_eq!(portal.with(|desk| desk.added.len()), 2, "it was not sent");
    portal.with(|desk| desk.adding = Serving::AtOnce);
    portal.land();
    // The answer is on its way to the thread that waits for it.
    let begun = Instant::now();
    while show(&driver, 1, "last").answer() == failed() {
        assert!(begun.elapsed() < super::fixture::LONG, "it was answered");
    }
    assert_eq!(portal.titles(), ["\"last\""]);
    assert_eq!(end(&driver, 1).answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_show_posts_nothing_once_the_half_closes() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let surface = surface(&bus.address);
    let on_close = surface.on_close();
    let driver = drive(surface);
    // The close is told before the engine's removal starts, and this show came before that.
    on_close();
    assert_eq!(show(&driver, 1, "T").answer(), failed());
    assert!(portal.with(|desk| desk.added.is_empty()));
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_close_removes_and_leaves_the_bus() {
    let (bus, portal, driver) = served();
    let _show = post(&driver, 1, "T");
    assert_eq!(portal.titles().len(), 1);
    driver.close();
    driver.wait_for_hooks();
    portal.wait_until("the close removes it", |desk| desk.shown.is_empty());
    let callers = portal.with(|desk| desk.callers.clone());
    assert_eq!(Peer::join(&bus).count_left(&callers), 0);
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_close_returns_while_the_portal_blocks() {
    let (bus, portal, driver) = served();
    let _show = post(&driver, 1, "T");
    let removals = portal.with(|desk| {
        desk.removing = Serving::Held;
        desk.removed.len()
    });
    let begun = Instant::now();
    driver.close();
    driver.wait_for_hooks();
    assert!(begun.elapsed() < BOUND, "it did not wait for the portal");
    portal.wait_until("the removal is sent", |desk| {
        desk.removed.len() == removals + 4
    });
    // Its bound ends it, and with it the connection.
    let callers = portal.with(|desk| desk.callers.clone());
    let peer = Peer::join(&bus);
    while peer.count_left(&callers) > 0 {
        assert!(begun.elapsed() < super::fixture::LONG, "a connection stays");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_close_beside_a_stuck_show_leaves_nothing() {
    let (_bus, portal, driver) = served();
    portal.with(|desk| desk.adding = Serving::Held);
    let _show = show(&driver, 1, "T");
    portal.wait_until("the show is posted", |desk| !desk.added.is_empty());
    driver.close();
    portal.wait_until("the close does not wait for it", |desk| {
        desk.removed.len() == 8
    });
    portal.land();
    portal.wait_until("the show's own post is removed", |desk| {
        desk.removed.len() > 8 && desk.shown.is_empty()
    });
}
