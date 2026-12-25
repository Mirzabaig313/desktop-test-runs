//! A post that lands after its show gave up on it.

use super::*;
use crate::platform::END_ALL;

/// A live update whose show gave up, with its post still on the way.
fn with_a_late_post(desk: &Desk, id: u32) {
    desk.screen.lock().keeps_late = true;
    let show = desk.show(id, &titled("late"));
    assert_eq!(show.answer(), Err(failure()));
}

#[test]
fn a_late_post_of_an_ended_one_goes() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    with_a_late_post(&desk, 1);
    assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
    desk.screen.land_late_post();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_late_post_after_an_end_all_goes() {
    let desk = Desk::swept();
    with_a_late_post(&desk, 1);
    assert_eq!(desk.call(END_ALL).answer(), Ok(Vec::new()));
    desk.screen.land_late_post();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_late_post_after_the_close_goes() {
    let desk = Desk::swept();
    with_a_late_post(&desk, 1);
    desk.close();
    desk.screen.land_late_post();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_late_post_of_a_live_one_stays() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    with_a_late_post(&desk, 1);
    desk.screen.land_late_post();
    // The first show's answer goes out, so the pace thread ends with all its work done.
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), [(0, "late".to_owned())]);
    assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_late_post_goes_from_a_slot_in_use() {
    let desk = Desk::swept();
    with_a_late_post(&desk, 1);
    // The other slots come first, so the fourth newer one gets the late post's.
    let newer: Vec<CallTicket> = (2..=5).map(|id| desk.posted(id, "newer")).collect();
    desk.screen.land_late_post();
    // The removal and the answers are the same thread's work.
    desk.engine.advance(1_000);
    for show in &newer {
        assert_eq!(show.answer(), shown());
    }
    desk.engine.wait_for_pace_end();
    let slots: Vec<usize> = desk.screen.titles().iter().map(|shown| shown.0).collect();
    assert_eq!(slots, [1, 2, 3]);
    desk.posted(5, "again");
    assert_eq!(desk.screen.titles()[0], (0, "again".to_owned()));
}

#[test]
fn a_late_removal_waits_for_a_call() {
    let desk = Desk::swept();
    with_a_late_post(&desk, 1);
    desk.screen.take_ends();
    let (came, go) = desk.screen.hold_next_show();
    desk.show(2, &titled("next"));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    desk.screen.land_late_post();
    desk.engine.shared.wait_for_waits(1);
    assert_eq!(desk.screen.take_ends(), []);
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.take_ends(), [Some(0)]);
}

#[test]
fn a_call_waits_for_a_late_removal() {
    let desk = Desk::swept();
    with_a_late_post(&desk, 1);
    let (came, go) = desk.screen.hold_next_end();
    desk.screen.land_late_post();
    came.recv_timeout(HANG_GUARD).expect("the removal runs");
    let show = desk.show(2, &titled("next"));
    go.send(()).expect("the removal waits");
    desk.driver.wait_for_calls();
    // Posted after the removal of every other text.
    assert_eq!(desk.screen.titles(), [(1, "next".to_owned())]);
    assert_eq!(show.try_answer(), None);
}

#[test]
fn a_panic_on_the_pace_thread_strands_nothing() {
    let desk = Desk::swept();
    with_a_late_post(&desk, 1);
    let held = desk.posted(2, "next");
    desk.screen.lock().panics = true;
    desk.screen.land_late_post();
    desk.engine.advance(1_000);
    assert_eq!(held.answer(), shown());
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    // The removal that panicked was made again after its wait.
    assert_eq!(desk.screen.take_ends(), [Some(0), Some(0), Some(0)]);
}

#[test]
fn a_post_that_lands_before_its_failure_goes() {
    let desk = Desk::swept();
    desk.screen.lock().keeps_late = true;
    desk.screen.lock().lands_at_once = true;
    let show = desk.show(1, &titled("late"));
    assert_eq!(show.answer(), Err(failure()));
    assert_eq!(desk.screen.titles(), []);
}
