//! No order of a show and an end leaves the show's text on screen, and each show is answered when
//! its interval has passed or its live update ended.

use super::*;
use crate::platform::{ACCESS, END_ALL};

/// Lets every call that the half runs beside a parked one go first. A half that runs one at a time
/// has none.
fn let_the_other_finish(desk: &Desk, other: &CallTicket) -> Option<Result<Vec<u8>, PluginError>> {
    (desk.engine.concurrency() > 1).then(|| other.answer())
}

/// A show is held before the engine looks at it, with `end` behind it.
fn end_behind_a_held_show(end: impl Fn(&Desk) -> CallTicket) {
    let desk = Desk::swept();
    let (came, go) = desk.engine.park_next_show();
    let show = desk.show(1, &titled("Uploading"));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    let end = end(&desk);
    let early = let_the_other_finish(&desk, &end);
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    assert_eq!(desk.screen.titles(), []);
    assert_eq!(desk.screen.posts().len(), 1);
    assert_eq!(show.answer(), shown());
    assert_eq!(early.unwrap_or_else(|| end.answer()), Ok(Vec::new()));
    assert_eq!(desk.counts(), (0, 0));
}

#[test]
fn an_end_behind_a_show_ends_it() {
    end_behind_a_held_show(|desk| desk.end(1));
}

#[test]
fn an_end_all_behind_a_show_ends_it() {
    end_behind_a_held_show(|desk| desk.call(END_ALL));
}

#[test]
fn an_end_waits_for_a_post_under_way() {
    let desk = Desk::swept();
    let (came, go) = desk.screen.hold_next_show();
    let show = desk.show(1, &titled("Uploading"));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    let end = desk.call(END_ALL);
    assert_eq!(end.try_answer(), None);
    go.send(()).expect("the show waits");
    assert_eq!(end.answer(), Ok(Vec::new()));
    assert_eq!(show.answer(), shown());
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn one_call_runs_at_a_time() {
    let desk = Desk::new();
    assert_eq!(desk.engine.concurrency(), 1);
    let channel = desk.engine.channel();
    assert_eq!(channel.name(), crate::CHANNEL.name());
    assert_eq!(channel.message_limit(), crate::MAX_MESSAGE_BYTES);
    assert!(channel.is_sensitive());
}

#[test]
fn a_show_is_answered_after_its_interval() {
    let desk = Desk::swept();
    let show = desk.posted(1, "Uploading");
    desk.engine.shared.wait_for_waits(1);
    assert_eq!(show.try_answer(), None);
    desk.engine.advance_and_look(999);
    assert_eq!(show.try_answer(), None);
    desk.engine.advance(1);
    assert_eq!(show.answer(), shown());
    assert_eq!(desk.screen.titles(), [(0, "Uploading".to_owned())]);
    desk.engine.wait_for_pace_end();
}

#[test]
fn each_show_waits_for_its_own_interval() {
    let desk = Desk::swept();
    let first = desk.posted(1, "one");
    desk.engine.shared.wait_for_waits(1);
    desk.engine.advance_and_look(400);
    let second = desk.posted(2, "two");
    desk.engine.advance(600);
    assert_eq!(first.answer(), shown());
    desk.engine.advance_and_look(399);
    assert_eq!(second.try_answer(), None);
    desk.engine.advance(1);
    assert_eq!(second.answer(), shown());
    desk.engine.wait_for_pace_end();
    // The thread that left is replaced.
    let third = desk.posted(1, "three");
    desk.engine.advance(1_000);
    assert_eq!(third.answer(), shown());
}

#[test]
fn an_end_answers_while_a_show_waits() {
    let desk = Desk::swept();
    let first = desk.posted(1, "one");
    let second = desk.posted(2, "two");
    assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
    // The clock stands still: the end answered its own show and no other.
    assert_eq!(first.answer(), shown());
    assert_eq!(second.try_answer(), None);
    assert_eq!(desk.screen.titles(), [(1, "two".to_owned())]);
    assert_eq!(desk.call(ACCESS).answer(), Ok(vec![1, 2, 0, 0, 0, 0]));
}

#[test]
fn an_end_all_answers_every_held_show() {
    let desk = Desk::swept();
    let shows: Vec<CallTicket> = (1..=4).map(|id| desk.posted(id, "a title")).collect();
    assert_eq!(desk.counts(), (4, 4));
    assert_eq!(desk.call(END_ALL).answer(), Ok(Vec::new()));
    for show in shows {
        assert_eq!(show.answer(), shown());
    }
    assert_eq!(desk.screen.titles(), []);
    assert_eq!(desk.screen.take_ends(), [None]);
}

#[test]
fn a_second_show_answers_the_held_one() {
    let desk = Desk::swept();
    let first = desk.posted(1, "one");
    let second = desk.posted(1, "two");
    assert_eq!(first.answer(), shown());
    assert_eq!(second.try_answer(), None);
    assert_eq!(desk.counts(), (1, 1));
    assert_eq!(desk.screen.titles(), [(0, "two".to_owned())]);
}

#[test]
fn a_refused_pace_thread_answers_at_once() {
    let desk = Desk::swept();
    desk.engine.refuse_pace_thread();
    assert_eq!(desk.posted(1, "one").answer(), shown());
    assert_eq!(desk.counts(), (1, 0));
}
