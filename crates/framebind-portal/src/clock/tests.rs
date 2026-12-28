use std::future::{pending, ready};
use std::sync::mpsc;
use std::thread;

use super::*;
use crate::connection::block_on;

const LONG: Duration = Duration::from_secs(10);

/// Only stops a hang.
fn wait_until(what: &str, is_so: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_so() {
        assert!(start.elapsed() < LONG, "{what}");
        thread::sleep(Duration::from_micros(100));
    }
}

#[test]
fn a_held_clock_ends_a_wait_when_its_time_passed() {
    let clock = Clock::held();
    let start = clock.now();
    let (ended_to, ended) = mpsc::channel();
    let of_call = clock.clone();
    let waiting = thread::spawn(move || {
        let limited = block_on(of_call.within(2_000, pending::<()>()));
        ended_to.send(limited).expect("the test waits");
        block_on(of_call.hold_removal(500));
    });
    wait_until("the limit begins", || clock.is_limiting());
    assert_eq!(clock.time_until_removal(), None);
    clock.pass(Duration::from_millis(1_999));
    assert!(clock.is_limiting() && ended.try_recv().is_err());
    clock.pass(Duration::from_millis(1));
    assert!(!clock.is_limiting(), "at once, before the call saw it");
    assert_eq!(ended.recv_timeout(LONG), Ok(None));
    wait_until("the hold begins", || clock.time_until_removal().is_some());
    clock.pass(Duration::from_millis(100));
    let left = clock.time_until_removal();
    assert_eq!(left, Some(Duration::from_millis(400)));
    clock.pass(Duration::from_millis(400));
    waiting.join().expect("the hold ends");
    assert_eq!(clock.now() - start, Duration::from_millis(2_500));
}

#[test]
fn a_call_that_is_done_leaves_no_wait() {
    let clock = Clock::held();
    // Its first look comes before the step is done.
    let step = async {
        futures_lite::future::yield_now().await;
        7
    };
    assert_eq!(block_on(clock.within(5, step)), Some(7));
    assert!(!clock.is_limiting());
    assert_eq!(
        block_on(clock.within(0, ready(8))),
        Some(8),
        "the step first"
    );
}

#[test]
fn the_systems_clock_goes_by_itself() {
    let clock = Clock::default();
    let start = clock.now();
    assert_eq!(block_on(clock.within(1, pending::<()>())), None);
    block_on(clock.hold_removal(1));
    assert!(clock.now() - start >= Duration::from_millis(2));
    assert!(!clock.is_limiting() && clock.time_until_removal().is_none());
}
