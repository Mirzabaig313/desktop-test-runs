//! The close, the drop and the cancel.

use super::*;
use crate::platform::{ACCESS, END, END_ALL, MAX_CLOSE_REMOVAL_MS};

#[test]
fn a_close_removes_what_is_on_screen() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.posted(2, "two");
    desk.close();
    assert_eq!(desk.screen.titles(), []);
    assert_eq!(desk.screen.take_ends(), [None]);
}

#[test]
fn a_close_drops_the_held_answers() {
    let desk = Desk::swept();
    let (call, answers) = call_by_hand(SHOW, wire::show(1, &titled("one")).finish(), false);
    desk.engine.call(call);
    assert_eq!(desk.counts(), (1, 1));
    desk.close();
    assert_eq!(desk.counts(), (0, 0));
    // This call is not the driver's, which would have cancelled it.
    assert_eq!(answers.try_recv(), Ok(Err(PluginError::HostGone)));
    // The clock never moved: the thread leaves with nothing to answer.
    desk.engine.wait_for_pace_end();
}

#[test]
fn a_close_with_nothing_posted_asks_nothing() {
    let desk = Desk::new();
    desk.close();
    assert!(desk.screen.is_untouched());
    let desk = Desk::swept();
    desk.posted(1, "one");
    assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
    assert_eq!(desk.screen.take_ends(), [Some(0)]);
    desk.close();
    assert_eq!(desk.screen.take_ends(), []);
}

#[test]
fn a_close_waits_for_its_bound_at_most() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.engine.shared.wait_for_waits(1);
    let (came, go) = desk.screen.hold_next_end();
    let engine = Arc::clone(&desk.engine);
    let (closed_to, closed) = mpsc::channel();
    let closer = std::thread::spawn(move || {
        engine.close();
        let _ = closed_to.send(());
    });
    came.recv_timeout(HANG_GUARD).expect("the removal runs");
    // After the pace thread's wait for the interval, the close waits.
    desk.engine.shared.wait_for_waits(2);
    desk.engine.advance_and_look(MAX_CLOSE_REMOVAL_MS - 1);
    assert_eq!(closed.try_recv(), Err(mpsc::TryRecvError::Empty));
    desk.engine.advance(1);
    closed.recv_timeout(HANG_GUARD).expect("the close returns");
    closer.join().expect("the close");
    // The removal goes on.
    assert_eq!(desk.screen.titles().len(), 1);
    go.send(()).expect("the removal waits");
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

/// The real clock, which every other test leaves out.
#[test]
fn a_close_ends_on_the_real_clock() {
    let screen = FakeScreen::new();
    let engine = Arc::new(LiveUpdateEngine::new(Arc::clone(&screen)));
    let driver = HalfDriver::new(Arc::clone(&engine) as Arc<dyn PlatformHalf>);
    driver.call(SHOW, wire::show(1, &titled("one")).finish());
    driver.wait_for_calls();
    let (came, go) = screen.hold_next_end();
    driver.close();
    came.recv_timeout(HANG_GUARD).expect("the removal runs");
    driver.wait_for_hooks();
    assert_eq!(screen.titles().len(), 1);
    go.send(()).expect("the removal waits");
}

#[test]
fn a_close_beside_a_stuck_show_clears_the_rest() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    let (came, go) = desk.screen.hold_next_show();
    desk.show(2, &titled("two"));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    desk.driver.close();
    desk.engine.wait_for_close();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    desk.driver.wait_for_hooks();
    // It landed after the removal, and its own call took it away.
    assert_eq!(desk.screen.posts().len(), 2);
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_close_beside_a_show_not_yet_looked_at() {
    let desk = Desk::swept();
    let (came, go) = desk.engine.park_next_show();
    desk.show(1, &titled("one"));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    desk.close();
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    assert_eq!(desk.screen.posts(), []);
}

#[test]
fn a_closed_engine_uses_no_surface() {
    let desk = Desk::new();
    desk.engine.close();
    assert_eq!(desk.call(ACCESS).answer(), Err(PluginError::HostGone));
    let show = desk.show(1, &titled("one")).answer();
    assert_eq!(show, Err(PluginError::HostGone));
    assert!(desk.screen.is_untouched());
}

/// A thread can have taken the call before the close and have it looked at after. Its answer reaches
/// nobody, and the app has ended everything: what an earlier run left would stay if the engine used
/// no surface here, as a test here once asserted.
#[test]
fn an_end_after_the_close_removes_an_earlier_runs() {
    for (method, payload) in [(END_ALL, Vec::new()), (END, wire::end(1))] {
        let desk = Desk::new();
        desk.screen.lock().shown[3] = Some(titled("an earlier run's"));
        desk.engine.close();
        assert!(desk.screen.is_untouched(), "the close knows of no call");
        let (call, answers) = call_by_hand(method, payload, true);
        desk.engine.call(call);
        assert!(answers.try_recv().is_err(), "the host ended it");
        desk.engine.wait_for_pace_end();
        assert_eq!(desk.screen.titles(), [], "method {method}");
        assert_eq!(desk.screen.take_ends(), [None], "once");
    }
}

#[test]
fn ends_after_the_close_remove_once() {
    for has_earlier_call in [false, true] {
        let desk = Desk::new();
        if has_earlier_call {
            desk.call(ACCESS).answer().expect("the state");
            desk.engine.close();
            desk.engine.wait_for_pace_end();
            desk.screen.take_ends();
        } else {
            desk.engine.close();
        }
        for _ in 0..2 {
            let (call, _answers) = call_by_hand(END_ALL, Vec::new(), true);
            desk.engine.call(call);
            desk.engine.wait_for_pace_end();
        }
        let expected: &[Option<usize>] = if has_earlier_call { &[] } else { &[None] };
        assert_eq!(
            desk.screen.take_ends(),
            expected,
            "an earlier call: {has_earlier_call}"
        );
    }
}

#[test]
fn a_drop_with_no_close_removes_too() {
    let screen = FakeScreen::new();
    let engine = LiveUpdateEngine::with_fake_clock(Arc::clone(&screen));
    let (call, _answers) = call_by_hand(SHOW, wire::show(1, &titled("one")).finish(), false);
    engine.call(call);
    screen.take_ends();
    let (came, go) = screen.hold_next_end();
    // It waits for nothing: the removal is held.
    drop(engine);
    came.recv_timeout(HANG_GUARD).expect("the removal runs");
    go.send(()).expect("the removal waits");
}

#[test]
fn a_cancel_returns_while_the_surface_blocks() {
    let desk = Desk::swept();
    let (came, go) = desk.screen.hold_next_show();
    let show = desk.show(1, &titled("one"));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    desk.driver.cancel(&show);
    desk.driver.wait_for_hooks();
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    // It was posted, so it stays until its end.
    assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_show_cancelled_before_its_post_posts_nothing() {
    let desk = Desk::swept();
    let (call, answers) = call_by_hand(SHOW, wire::show(1, &titled("one")).finish(), true);
    desk.engine.call(call);
    assert_eq!(desk.screen.posts(), []);
    assert_eq!(desk.counts(), (0, 0));
    assert!(answers.try_recv().is_err());
}

#[test]
fn a_cancelled_end_still_ends() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    let (call, _answers) = call_by_hand(END_ALL, Vec::new(), true);
    desk.engine.call(call);
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_close_beside_a_failing_end_all_clears() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    let (came, go) = desk.screen.hold_next_end();
    desk.call(END_ALL);
    came.recv_timeout(HANG_GUARD).expect("the end-all runs");
    desk.driver.close();
    desk.engine.wait_for_close();
    desk.engine.wait_for_pace_end();
    desk.screen.fail_ends(1);
    go.send(()).expect("the end-all waits");
    desk.driver.wait_for_calls();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_close_beside_a_panicking_show_clears() {
    let desk = Desk::swept();
    desk.screen.lock().panics_after_post = true;
    let (came, go) = desk.screen.hold_next_show();
    desk.show(1, &titled("one"));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    desk.driver.close();
    desk.engine.wait_for_close();
    desk.engine.wait_for_pace_end();
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.posts().len(), 1);
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_close_is_the_last_try() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.fail_ends(1);
    desk.close();
    // The clock stands still: the thread ends with no other try to wait for.
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.take_ends(), [None]);
}

#[test]
fn a_close_that_was_overtaken_removes_again() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.screen.lock().overtaking_ends = 1;
    desk.close();
    assert_eq!(desk.screen.titles(), [(0, "one".to_owned())]);
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

/// The app starts, ends everything and closes, before a thread took the call.
#[test]
fn a_queued_end_removes_an_earlier_runs() {
    for (method, payload) in [(END_ALL, Vec::new()), (END, wire::end(1))] {
        let desk = Desk::new();
        desk.screen.lock().shown[3] = Some(titled("an earlier run's"));
        desk.engine.unrun(call_by_hand(method, payload, true).0);
        desk.close();
        assert_eq!(desk.screen.titles(), [], "method {method}");
    }
}

#[test]
fn another_queued_call_removes_nothing() {
    let desk = Desk::new();
    let calls = [
        (SHOW, wire::show(1, &titled("new")).finish()),
        (ACCESS, Vec::new()),
        (END, vec![1]),
        (END_ALL, vec![0]),
    ];
    for (method, payload) in calls {
        desk.engine.unrun(call_by_hand(method, payload, true).0);
    }
    desk.close();
    assert!(desk.screen.is_untouched());
}

#[test]
fn a_queued_end_all_behind_a_show_ends_it() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    let (came, go) = desk.screen.hold_next_show();
    desk.show(2, &titled("two"));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    let end = desk.call(END_ALL);
    desk.driver.close();
    assert_eq!(end.answer(), Err(PluginError::HostGone));
    desk.engine.wait_for_close();
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

/// A failed end is made again by the pace thread, and is held there with a second live update on
/// screen.
fn with_a_held_retry() -> (Desk, Sender<()>) {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.posted(2, "two");
    desk.screen.fail_ends(1);
    assert_eq!(desk.end(1).answer(), Err(failure()));
    let (came, go) = desk.screen.hold_next_end();
    desk.engine.advance(1_000);
    came.recv_timeout(HANG_GUARD).expect("the retry runs");
    (desk, go)
}

#[test]
fn a_close_beside_a_hung_retry_clears() {
    let (desk, go) = with_a_held_retry();
    desk.driver.close();
    desk.engine.wait_for_close_thread();
    assert_eq!(desk.screen.titles(), [], "the retry has not come back");
    desk.engine.advance(MAX_CLOSE_REMOVAL_MS);
    desk.driver.wait_for_hooks();
    go.send(()).expect("the retry waits");
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_panicking_close_removal_ends_its_thread() {
    let (desk, go) = with_a_held_retry();
    desk.screen.lock().panics = true;
    desk.driver.close();
    desk.engine.wait_for_close_thread();
    assert_eq!(desk.screen.titles().len(), 2);
    // The pace thread makes it once it is back.
    go.send(()).expect("the retry waits");
    desk.driver.wait_for_hooks();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_refused_close_thread_leaves_it_to_the_pace() {
    let (desk, go) = with_a_held_retry();
    desk.engine.refuse_pace_thread();
    desk.driver.close();
    desk.engine.wait_for_close_thread();
    assert_eq!(desk.screen.titles().len(), 2);
    go.send(()).expect("the retry waits");
    desk.driver.wait_for_hooks();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_close_waits_for_its_own_thread() {
    let (desk, go) = with_a_held_retry();
    let (came, close_go) = desk.screen.hold_next_end();
    desk.driver.close();
    came.recv_timeout(HANG_GUARD)
        .expect("the close's removal runs");
    go.send(()).expect("the retry waits");
    // With the retry over, only the close's own removal holds the close.
    desk.engine.wait_for_pace_end();
    assert!(!desk.engine.is_removal_over());
    close_go.send(()).expect("the removal waits");
    desk.driver.wait_for_hooks();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn an_end_all_refused_its_turn_leaves_nothing() {
    let (desk, go) = with_a_held_retry();
    let end = desk.call(END_ALL);
    desk.driver.close();
    go.send(()).expect("the retry waits");
    desk.driver.wait_for_hooks();
    assert_eq!(end.answer(), Err(PluginError::HostGone));
    desk.driver.wait_for_calls();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

/// The end of all fails at last, after the close made its own beside it.
#[test]
fn a_late_failure_keeps_the_closes_second_removal() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    let (came, go) = desk.screen.hold_next_end();
    desk.call(END_ALL);
    came.recv_timeout(HANG_GUARD).expect("the end-all runs");
    desk.screen.lock().overtaking_ends = 1;
    desk.driver.close();
    desk.engine.wait_for_close();
    assert_eq!(desk.screen.titles().len(), 1, "it was only asked for");
    desk.screen.fail_ends(1);
    go.send(()).expect("the end-all waits");
    desk.driver.wait_for_calls();
    desk.engine.advance(1_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}
