//! The connection: how long there is one, and how a removal gets through when it is lost and when
//! the portal restarts.

use std::sync::Arc;
use std::time::Instant;

use super::fixture::{LONG, Peer, bounded, is_alone, open_sockets, thread_names};
use super::{
    FakePortal, SHORT_MS, Serving, TestBus, drive, driver_within, end_all, failed, post, served,
    show, surface,
};

/// The callers since `known` of them, each once.
fn new_callers(portal: &FakePortal, known: usize) -> Vec<String> {
    let mut callers = portal.with(|desk| desk.callers.split_off(known));
    callers.dedup();
    callers
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn there_is_one_connection_while_something_shows() {
    let (bus, portal, driver) = served();
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    let known = portal.with(|desk| desk.callers.len());
    let _first = post(&driver, 1, "T");
    let _other = post(&driver, 2, "T");
    let _update = post(&driver, 1, "T");
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    let callers = new_callers(&portal, known);
    assert_eq!(callers.len(), 1, "one connection");
    assert_eq!(Peer::join(&bus).count_left(&callers), 0, "it ended");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_lost_connection_is_made_again() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let surface = surface(&bus.address);
    let link = Arc::clone(&surface.link);
    let driver = drive(surface);
    let _show = post(&driver, 1, "first");
    let lose = || {
        let connection = bounded(link.connection()).expect("one is held");
        bounded(connection.close()).expect("it is closed");
    };
    lose();
    let _update = post(&driver, 1, "second");
    assert_eq!(portal.titles(), ["\"second\""]);
    lose();
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert!(portal.titles().is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_connection_lost_in_a_call_is_made_again() {
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let surface = surface(&bus.address);
    let link = Arc::clone(&surface.link);
    let driver = drive(surface);
    portal.with(|desk| desk.adding = Serving::Held);
    let _show = show(&driver, 1, "T");
    portal.wait_until("the show waits", |desk| desk.added.len() == 1);
    portal.with(|desk| desk.adding = Serving::AtOnce);
    let connection = bounded(link.connection()).expect("the show has one");
    bounded(connection.close()).expect("it is closed");
    driver.wait_for_calls();
    assert_eq!(portal.titles(), ["\"T\""], "the call sent it again");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_removal_goes_to_the_portal_that_took_over() {
    let (bus, portal, driver) = served();
    let _show = post(&driver, 1, "T");
    let swept = portal.with(|desk| {
        desk.removing = Serving::Held;
        desk.removed.len()
    });
    let ended = end_all(&driver);
    portal.wait_until("the removal waits", |desk| desk.removed.len() > swept);
    let screen = portal.with(|desk| std::mem::take(&mut desk.shown));
    let next = FakePortal::serve_again(&bus.address, screen);
    drop(portal);
    assert_eq!(ended.answer(), Ok(Vec::new()), "within the one call");
    assert!(next.titles().is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_removal_waits_for_a_portal_that_left() {
    let (bus, portal, driver) = served();
    let _show = post(&driver, 1, "T");
    let screen = portal.leave();
    assert_eq!(screen.len(), 1);
    // It may still be on screen, and the engine asks again.
    assert_eq!(end_all(&driver).answer(), failed());
    assert_eq!(end_all(&driver).answer(), failed(), "also the next time");
    let portal = FakePortal::serve_again(&bus.address, screen);
    portal.wait_until("the portal that came back removes it", |desk| {
        desk.shown.is_empty()
    });
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn an_ended_half_leaves_nothing_open() {
    if !is_alone("portal::tests::connection::an_ended_half_leaves_nothing_open") {
        return;
    }
    let bus = TestBus::start();
    let portal = FakePortal::serve(&bus.address);
    let sockets = open_sockets();
    for adding in [Serving::AtOnce, Serving::Held, Serving::AtOnce] {
        portal.with(|desk| desk.adding = adding);
        let driver = driver_within(&bus.address, SHORT_MS);
        let _show = show(&driver, 1, "T").answer();
        driver.close();
        driver.wait_for_hooks();
        drop(driver);
        let callers = portal.with(|desk| std::mem::take(&mut desk.callers));
        assert_eq!(Peer::join(&bus).count_left(&callers), 0);
    }
    // The engine's second removal comes a second after the close, on a connection of its own.
    let begun = Instant::now();
    let is_ours = |name: &String| name.starts_with("framebind-live");
    while thread_names().iter().any(is_ours) {
        assert!(begun.elapsed() < LONG, "a thread stays");
    }
    assert_eq!(open_sockets(), sockets);
    for name in thread_names() {
        assert!(!name.starts_with("zbus"), "an executor of zbus's: {name}");
    }
}
