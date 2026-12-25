//! What lands after its show or its end: an overtaken post, one whose show gave up on it, and the
//! close beside both.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::fixture::{Peer, bounded};
use super::{
    BOUND, FakePortal, IS_SHOWN, SHORT_MS, Serving, TestBus, drive, driver_within, end, end_all,
    failed, id, post, served, show, stacking_surface, surface,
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
    portal.with(|desk| {
        desk.adding = Serving::Held;
        // Sooner than the 50 ms that this half holds a removal back.
        desk.number_after = Duration::from_millis(30);
    });
    assert_eq!(show(&driver, 1, "T").answer(), failed());
    assert_eq!(end_all(&driver).answer(), failed(), "it may come yet");
    wait_for_tries(&portal);
    portal.with(|desk| assert_eq!(count(&desk.removed, 0), 1, "the sweep's alone"));
    let landed = Instant::now();
    portal.land();
    portal.wait_until("the late post is removed", |desk| desk.shown.is_empty());
    assert!(landed.elapsed() < Duration::from_secs(3), "no try was due");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_post_whose_portal_left_may_have_landed() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let driver = driver_within(&bus.address, SHORT_MS);
    portal.with(|desk| desk.adding = Serving::Unanswered);
    assert_eq!(show(&driver, 1, "T").answer(), failed());
    assert_eq!(end_all(&driver).answer(), failed());
    wait_for_tries(&portal);
    let screen = portal.with(|desk| desk.shown.clone());
    let next = FakePortal::serve_again(&bus.address, screen);
    let left = Instant::now();
    drop(portal);
    next.wait_until("the next one removes it", |desk| desk.shown.is_empty());
    assert!(left.elapsed() < Duration::from_secs(3), "no try was due");
}

/// How many removals of `slot` a portal got.
fn count(removed: &[String], slot: usize) -> usize {
    removed.iter().filter(|name| **name == id(slot)).count()
}

/// Waits for the engine's tries 1 s and 3 s after an end-all that failed. The next one is 4 s later.
fn wait_for_tries(portal: &FakePortal) {
    // After the sweep's and the end-all's own.
    portal.wait_until("the engine asks again", |desk| count(&desk.removed, 3) >= 4);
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
        std::thread::yield_now();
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

/// Longer than a post's own call takes, and shorter than a removal is held back.
const SLOW: Duration = Duration::from_millis(400);

/// The same, for a removal at the close.
const SLOW_AT_CLOSE: Duration = Duration::from_millis(150);

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_end_right_behind_a_post_reaches_it() {
    for stacks in [false, true] {
        let bus = TestBus::start();
        let portal = FakePortal::serve(&bus.address);
        portal.with(|desk| {
            desk.stacks = stacks;
            desk.number_after = SLOW;
        });
        let driver = drive(stacking_surface(&bus.address, stacks));
        let _show = show(&driver, 1, "first");
        assert_eq!(end(&driver, 1).answer(), Ok(Vec::new()));
        assert!(portal.titles().is_empty(), "stacks: {stacks}");
        let _show = show(&driver, 2, "second");
        let _update = show(&driver, 2, "third");
        assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
        assert!(portal.titles().is_empty(), "stacks: {stacks}");
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_close_right_behind_a_post_reaches_it() {
    for adding in [Serving::AtOnce, Serving::Unanswered] {
        let (_bus, portal, driver) = served();
        portal.with(|desk| {
            desk.adding = adding;
            desk.number_after = SLOW_AT_CLOSE;
        });
        let _show = show(&driver, 1, "T");
        portal.wait_until("it is posted", |desk| !desk.added.is_empty());
        driver.close();
        portal.wait_until("the close removes it", |desk| desk.shown.is_empty());
    }
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_first_post_that_was_sent_twice_is_removed() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    portal.with(|desk| {
        desk.stacks = true;
        desk.adding = Serving::Unanswered;
    });
    let surface = stacking_surface(&bus.address, true);
    let link = Arc::clone(&surface.link);
    let driver = drive(surface);
    let _show = show(&driver, 1, "T");
    portal.wait_until("the show waits", |desk| desk.added.len() == 1);
    portal.with(|desk| desk.adding = Serving::AtOnce);
    let connection = bounded(link.connection()).expect("the show has one");
    bounded(connection.close()).expect("it is closed");
    driver.wait_for_calls();
    assert_eq!(portal.with(|desk| desk.added.len()), 2, "it was sent again");
    assert_eq!(portal.titles(), ["\"T\""], "in place of the first");
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_slot_used_again_leaves_nothing() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    portal.with(|desk| {
        desk.stacks = true;
        desk.adding = Serving::Overtaken;
    });
    let driver = drive(stacking_surface(&bus.address, true));
    let _show = show(&driver, 1, "overtaken");
    assert_eq!(end(&driver, 1).answer(), Ok(Vec::new()));
    portal.land();
    portal.with(|desk| desk.adding = Serving::AtOnce);
    // The fifth show has the first one's slot, and the engine asks for no second removal there.
    let _shows = [2, 3, 4].map(|id| show(&driver, id, "other"));
    let _last = post(&driver, 5, "last");
    let mut titles = portal.titles();
    titles.dedup();
    assert_eq!(titles, ["\"other\"", "\"last\""]);
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
}
