//! The connection's bookkeeping: who ends it, and one that takes no further message.

use futures_lite::future;

use super::super::call::{Answers, method};
use super::super::tests::fixture::{TestBus, bounded};
use super::super::{Bus, NOTIFICATION};
use super::{Arc, CLOSE_REMOVAL_HOLD_MS, Duration, LateWait, Link, REMOVAL_HOLD_MS};

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_message_sent_in_part_ends_the_connection() {
    let bus = TestBus::start();
    let link = Arc::new(Link::new(bus.bus(), REMOVAL_HOLD_MS));
    let user = link.enter();
    let connection = bounded(link.connection()).expect("the bus takes it");
    link.begin_post(0);
    bus.freeze();
    // More than the socket holds.
    let message =
        method(NOTIFICATION, "AddNotification").and_then(|call| call.build(&"x".repeat(1 << 20)));
    let sent = zbus::block_on(future::poll_once(
        Answers::of(&connection).send(&link, message),
    ));
    assert!(sent.is_none(), "the bus reads nothing");
    assert!(
        link.lock().connection.is_none(),
        "the next call has its own"
    );
    assert_eq!(link.lock().given_up.len(), 1);
    drop(connection);
    drop(user);
    assert!(link.lock().given_up.is_empty(), "it is ended");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn the_last_user_ends_the_connection() {
    let bus = TestBus::start();
    let link = Arc::new(Link::new(bus.bus(), REMOVAL_HOLD_MS));
    for closes in [false, true] {
        let (first, second) = (link.enter(), link.enter());
        drop(bounded(link.connection()).expect("the bus takes it"));
        link.begin_post(2);
        if closes {
            link.close();
        }
        drop(first);
        assert!(link.lock().connection.is_some(), "a call still uses it");
        if !closes {
            link.take_posts(2..3);
        }
        drop(second);
        assert!(link.lock().connection.is_none());
    }
}

#[test]
fn a_closed_half_waits_for_no_late_answer() {
    let link = Arc::new(Link::new(Bus::Session, REMOVAL_HOLD_MS));
    let wait = LateWait::begin(&link, 1).expect("it is open");
    assert!(link.is_late(1) && !link.is_late(0));
    link.close();
    bounded(link.closed(1));
    drop(wait);
    assert!(!link.is_late(1));
    assert!(LateWait::begin(&link, 1).is_none());
}

#[test]
fn a_removal_waits_for_the_posts_age() {
    let ms = |ms: u32| Duration::from_millis(ms.into());
    let link = Arc::new(Link::new(Bus::Session, REMOVAL_HOLD_MS));
    assert_eq!(link.removal_hold(0), Duration::ZERO, "nothing was posted");
    link.begin_post(0);
    assert_eq!(link.removal_hold(0), ms(REMOVAL_HOLD_MS));
    link.end_post(0);
    let left = link.removal_hold(0);
    assert!(left > ms(CLOSE_REMOVAL_HOLD_MS) && left <= ms(REMOVAL_HOLD_MS));
    assert_eq!(link.removal_hold(1), Duration::ZERO, "another slot's");
    link.close();
    assert_eq!(link.removal_hold(0), ms(CLOSE_REMOVAL_HOLD_MS));
}
