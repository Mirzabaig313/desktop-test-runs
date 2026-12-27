//! The connection's bookkeeping: who ends it, one that takes no further message, and a caught panic.

use std::any::Any;
use std::cell::{Cell, RefCell};

use futures_lite::future;

use super::super::NOTIFICATION;
use super::super::call::{Answers, method};
use super::super::late::LateAnswer;
use super::super::tests::fixture::{TestBus, bounded};
use super::ConnectionLife::WhileShown;
use super::{
    Arc, Bus, CLOSE_REMOVAL_HOLD_MS, Duration, LateWait, Link, REMOVAL_HOLD_MS, SECOND_REMOVAL_MS,
};

thread_local! {
    /// Whether the next work on this thread that catches a panic has one.
    static PANICS_NEXT: Cell<bool> = const { Cell::new(false) };
    /// What the payload function got on this thread.
    static PAYLOADS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

/// Where work starts whose panic is caught.
pub(super) fn enter_caught() {
    if PANICS_NEXT.take() {
        panic!("a test's");
    }
}

impl<const SLOTS: usize> Link<SLOTS> {
    /// Has every removal that was asked for be old enough for the second one.
    pub(in super::super) fn age_removals(&self) {
        let second = Duration::from_millis(SECOND_REMOVAL_MS.into());
        for slot in &mut self.lock().slots {
            slot.asked_at = slot.asked_at.and_then(|at| at.checked_sub(second));
        }
    }

    /// Has the close be `time` longer ago.
    fn age_close(&self, time: Duration) {
        let mut state = self.lock();
        state.closed_at = state.closed_at.and_then(|at| at.checked_sub(time));
    }
}

fn keep_payload(payload: Box<dyn Any + Send>) {
    let text = payload.downcast_ref::<&str>().expect("the test's own");
    PAYLOADS.with_borrow_mut(|payloads| payloads.push(text));
}

/// As many as the Live Updates plugin has.
const SLOTS: usize = 4;

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_message_sent_in_part_ends_the_connection() {
    let bus = TestBus::start();
    let link = Arc::new(Link::<SLOTS>::new(
        bus.bus(),
        REMOVAL_HOLD_MS,
        WhileShown,
        None,
        drop,
    ));
    let user = link.enter();
    let (connection, _) = bounded(link.connection()).expect("the bus takes it");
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
    let link = Arc::new(Link::<SLOTS>::new(
        bus.bus(),
        REMOVAL_HOLD_MS,
        WhileShown,
        None,
        drop,
    ));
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
            link.take_posts(&[2]);
        }
        drop(second);
        assert!(link.lock().connection.is_none());
    }
}

#[test]
fn a_closed_half_waits_for_no_late_answer() {
    let link = Arc::new(Link::<SLOTS>::new(
        Bus::Session,
        REMOVAL_HOLD_MS,
        WhileShown,
        None,
        drop,
    ));
    let wait = LateWait::begin(&link, 1).expect("it is open");
    assert!(link.is_unanswered(1) && !link.is_unanswered(0));
    link.close();
    bounded(link.closed(1));
    drop(wait);
    assert!(!link.is_unanswered(1));
    assert!(LateWait::begin(&link, 1).is_none());
}

#[test]
fn a_removal_waits_for_the_posts_age() {
    let ms = |ms: u32| Duration::from_millis(ms.into());
    let link = Arc::new(Link::<SLOTS>::new(
        Bus::Session,
        REMOVAL_HOLD_MS,
        WhileShown,
        None,
        drop,
    ));
    assert_eq!(link.removal_hold(0), Duration::ZERO, "nothing was posted");
    link.begin_post(0);
    assert_eq!(link.removal_hold(0), ms(REMOVAL_HOLD_MS));
    link.end_post(0);
    let left = link.removal_hold(0);
    assert!(left > ms(CLOSE_REMOVAL_HOLD_MS) && left <= ms(REMOVAL_HOLD_MS));
    assert_eq!(link.removal_hold(1), Duration::ZERO, "another slot's");
    link.close();
    let at_close = link.removal_hold(0);
    assert!(at_close <= ms(CLOSE_REMOVAL_HOLD_MS), "at most 200 ms");
    assert!(!at_close.is_zero(), "it is not sent at once");
    // Counted from the close: what the connection took is no longer waited for.
    link.age_close(ms(150));
    assert!(link.removal_hold(0) <= ms(CLOSE_REMOVAL_HOLD_MS - 150));
    link.age_close(ms(50));
    assert_eq!(link.removal_hold(0), Duration::ZERO);
}

#[test]
fn no_post_begins_once_the_half_closed() {
    let link = Link::<SLOTS>::new(Bus::Session, REMOVAL_HOLD_MS, WhileShown, None, drop);
    assert!(link.begin_post(0));
    link.close();
    assert!(!link.begin_post(1));
    assert!(!link.may_show(1), "it is no post");
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_panic_at_the_end_is_caught() {
    let bus = TestBus::start();
    let link = Arc::new(Link::<SLOTS>::new(
        bus.bus(),
        REMOVAL_HOLD_MS,
        WhileShown,
        None,
        keep_payload,
    ));
    let user = link.enter();
    drop(bounded(link.connection()).expect("the bus takes it"));
    PANICS_NEXT.set(true);
    drop(user);
    assert_eq!(PAYLOADS.take(), ["a test's"]);
    // The next call has a connection of its own, which ends as every other.
    let user = link.enter();
    drop(bounded(link.connection()).expect("the bus takes it"));
    drop(user);
    assert!(link.lock().connection.is_none());
    assert!(PAYLOADS.take().is_empty());
}

#[test]
#[ignore = "needs dbus-daemon: run with --include-ignored on Linux"]
fn a_post_may_have_landed_after_a_panic() {
    let bus = TestBus::start();
    let link = Link::<SLOTS>::new(bus.bus(), REMOVAL_HOLD_MS, WhileShown, None, keep_payload);
    let link = Arc::new(link);
    let user = link.enter();
    let answers = Answers::of(&bounded(link.connection()).expect("the bus takes it").0);
    let answer = LateAnswer::begin(&link, 0, answers).expect("it is open");
    drop(user);
    PANICS_NEXT.set(true);
    assert!(answer.wait(), "nothing is known of it");
    assert_eq!(PAYLOADS.take(), ["a test's"]);
    assert!(link.may_show(0) && !link.is_unanswered(0));
}
