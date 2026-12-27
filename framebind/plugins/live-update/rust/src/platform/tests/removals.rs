//! What is owed to the screen: the sweep of an earlier run, and a removal that failed.

use super::*;
use crate::platform::{ACCESS, END_ALL, SET_CHANNEL_NAME};

fn channel_name() -> Vec<u8> {
    wire::channel_name("Uploads").finish()
}

#[test]
fn every_first_call_sweeps_the_screen() {
    let calls = [
        (ACCESS, Vec::new()),
        (SET_CHANNEL_NAME, channel_name()),
        (END_ALL, Vec::new()),
        (crate::platform::END, wire::end(1)),
        (crate::platform::OPEN_PROMOTION_SETTINGS, Vec::new()),
        (crate::platform::REQUEST_NOTIFICATIONS, Vec::new()),
        (SHOW, wire::show(1, &titled("new")).finish()),
    ];
    for (method, payload) in calls {
        let desk = Desk::new();
        desk.screen.lock().shown[3] = Some(titled("an earlier run's"));
        desk.driver.call(method, payload);
        desk.driver.wait_for_calls();
        assert_eq!(desk.screen.take_ends(), [None], "method {method}");
        let left = desk.screen.titles();
        assert!(
            left.iter().all(|(_, title)| title == "new"),
            "method {method}"
        );
        desk.call(ACCESS);
        desk.driver.wait_for_calls();
        assert_eq!(desk.screen.take_ends(), [], "it sweeps once");
    }
}

#[test]
fn a_failed_end_is_made_again() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.fail_ends(1);
    assert_eq!(desk.end(1).answer(), Err(failure()));
    assert_eq!(desk.screen.titles(), [(0, "one".to_owned())]);
    desk.call(ACCESS);
    desk.driver.wait_for_calls();
    assert_eq!(desk.screen.take_ends(), [Some(0), Some(0)]);
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_failed_end_sent_again_fails_again() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.fail_ends(2);
    assert_eq!(desk.end(1).answer(), Err(failure()));
    assert_eq!(desk.end(1).answer(), Err(failure()));
    assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_failed_end_all_is_made_again() {
    let desk = Desk::swept();
    let show = desk.posted(1, "one");
    desk.screen.fail_ends(1);
    assert_eq!(desk.call(END_ALL).answer(), Err(failure()));
    assert_eq!(show.answer(), shown());
    desk.posted(2, "two");
    assert_eq!(desk.screen.take_ends(), [None, None]);
    assert_eq!(desk.screen.titles(), [(1, "two".to_owned())]);
}

#[test]
fn a_slot_that_owes_a_removal_is_not_given() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.fail_ends(2);
    assert_eq!(desk.end(1).answer(), Err(failure()));
    desk.posted(2, "two");
    let titles = [(0, "one".to_owned()), (1, "two".to_owned())];
    assert_eq!(desk.screen.titles(), titles);
}

#[test]
fn a_show_with_no_clean_slot_fails() {
    let desk = Desk::new();
    desk.screen.fail_ends(1);
    assert_eq!(desk.show(1, &titled("one")).answer(), Err(failure()));
    assert_eq!(desk.screen.posts(), []);
}

#[test]
fn every_owed_slot_is_tried() {
    let desk = Desk::swept();
    for id in 1..=3 {
        desk.posted(id, "a title");
    }
    desk.screen.fail_ends(2);
    assert_eq!(desk.end(1).answer(), Err(failure()));
    // Slot 0 fails again, and slot 1 is ended all the same.
    assert_eq!(desk.end(2).answer(), Err(failure()));
    assert_eq!(desk.screen.take_ends(), [Some(0), Some(0), Some(1)]);
    assert_eq!(desk.screen.titles().len(), 2);
}

#[test]
fn a_panic_of_a_removal_leaves_it_owed() {
    let desk = Desk::swept();
    let show = desk.posted(1, "one");
    desk.screen.lock().panics = true;
    let end = desk.end(1).answer();
    assert!(matches!(end, Err(PluginError::Plugin { code, .. }) if code == HALF_FAILED_CODE));
    assert!(show.answer().is_err());
    assert_eq!(desk.call(END_ALL).answer(), Ok(Vec::new()));
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_panic_of_a_show_is_ended() {
    let desk = Desk::swept();
    desk.screen.lock().panics_after_post = true;
    let show = desk.show(1, &titled("one")).answer();
    assert!(matches!(show, Err(PluginError::Plugin { code, .. }) if code == HALF_FAILED_CODE));
    desk.driver.wait_for_calls();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
    assert_eq!(desk.counts(), (0, 0));
}

#[test]
fn a_failed_end_all_needs_no_other_call() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.fail_ends(1);
    assert_eq!(desk.call(END_ALL).answer(), Err(failure()));
    desk.engine.advance_and_look(999);
    assert_eq!(desk.screen.titles(), [(0, "one".to_owned())]);
    desk.engine.advance(1);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_failing_removal_is_tried_less_often() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.fail_ends(9);
    assert_eq!(desk.end(1).answer(), Err(failure()));
    for seconds in [1, 2, 4, 8, 16, 32, 60, 60] {
        desk.screen.take_ends();
        desk.engine.advance_and_look(seconds * 1_000 - 1);
        assert_eq!(desk.screen.take_ends(), [], "within {seconds} s");
        desk.engine.advance_and_look(1);
        assert_eq!(desk.screen.take_ends(), [Some(0)], "after {seconds} s");
    }
    // A call tries at once, and the waits begin again.
    desk.screen.fail_ends(1);
    desk.call(ACCESS);
    desk.driver.wait_for_calls();
    assert_eq!(desk.screen.take_ends(), [Some(0)]);
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_busy_removal_is_the_engines_to_repeat() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.fail_ends(1);
    desk.screen.lock().end_error = Some(PluginError::Busy);
    // `Busy` would have the app's half send its end again.
    let end = desk.end(1).answer();
    assert!(matches!(end, Err(PluginError::Plugin { code, .. }) if code == HALF_FAILED_CODE));
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_removal_that_was_overtaken_is_made_again() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.lock().overtaking_ends = 1;
    assert_eq!(desk.call(END_ALL).answer(), Ok(Vec::new()));
    assert_eq!(desk.screen.titles(), [(0, "one".to_owned())]);
    desk.engine.advance_and_look(999);
    assert_eq!(desk.screen.take_ends(), [None]);
    desk.engine.advance(1);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_removal_is_asked_for_twice_at_most() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.lock().overtaking_ends = 9;
    assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.take_ends(), [Some(0), Some(0)]);
}

#[test]
fn a_second_removal_spares_a_newer_one() {
    let desk = Desk::swept();
    for id in 1..=4 {
        desk.posted(id, "old");
    }
    desk.screen.lock().overtaking_ends = 1;
    assert_eq!(desk.call(END_ALL).answer(), Ok(Vec::new()));
    // It replaces what its slot shows.
    let newer = desk.posted(5, "newer");
    desk.engine.advance(1_000);
    assert_eq!(newer.answer(), shown());
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), [(0, "newer".to_owned())]);
}

/// Every slot shows something, and the end of all was overtaken.
fn with_overtaken_ends() -> Desk {
    let desk = Desk::swept();
    for id in 1..=4 {
        desk.posted(id, "old");
    }
    desk.screen.lock().overtaking_ends = 1;
    assert_eq!(desk.call(END_ALL).answer(), Ok(Vec::new()));
    assert_eq!(desk.screen.titles().len(), 4);
    desk
}

#[test]
fn a_refused_show_keeps_the_second_removal() {
    for outcome in [Outcome::NotificationsOff, Outcome::ChannelOff] {
        let desk = with_overtaken_ends();
        desk.screen.answer_next_show(Ok(reply(outcome)));
        desk.show(5, &titled("new"));
        desk.driver.wait_for_calls();
        desk.engine.advance(1_000);
        desk.engine.wait_for_pace_end();
        assert_eq!(desk.screen.titles(), [], "{outcome:?}");
    }
}

#[test]
fn a_failed_show_keeps_the_second_removal() {
    let desk = with_overtaken_ends();
    desk.screen.answer_next_show(Err(failure()));
    assert_eq!(desk.show(5, &titled("new")).answer(), Err(failure()));
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_show_taken_after_a_refused_one_stays() {
    let desk = with_overtaken_ends();
    // Each takes the slot that was used longest ago, so the fifth is back at the first.
    for id in 5..=8 {
        desk.screen
            .answer_next_show(Ok(reply(Outcome::NotificationsOff)));
        desk.show(id, &titled("refused"));
        desk.driver.wait_for_calls();
    }
    desk.posted(9, "newer");
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), [(0, "newer".to_owned())]);
}
