//! A live update with no show for its `stale_after_ms` goes, where the system leaves it.

use super::*;
use crate::LockScreen;

fn stale_after(millis: u32) -> LiveContent {
    LiveContent {
        stale_after_ms: millis,
        ..titled("one")
    }
}

/// A desk whose system removes no stale post.
fn desk() -> Desk {
    let desk = Desk::swept();
    desk.screen.lock().leaves_stale_posts = true;
    desk
}

/// Shows `content` as live update 1, and lets the show be answered.
fn answered(desk: &Desk, content: &LiveContent) {
    let show = desk.show(1, content);
    desk.driver.wait_for_calls();
    desk.engine.advance_and_look(1_000);
    assert_eq!(show.answer(), shown());
}

#[test]
fn a_stale_one_goes_in_time() {
    let desk = desk();
    answered(&desk, &stale_after(60_000));
    desk.engine.advance_and_look(58_999);
    assert_eq!(desk.screen.titles().len(), 1);
    desk.engine.advance(1);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
    assert_eq!(desk.screen.take_ends(), [Some(0)]);
}

#[test]
fn a_show_begins_the_time_again() {
    let desk = desk();
    answered(&desk, &stale_after(60_000));
    desk.engine.advance_and_look(50_000);
    answered(&desk, &stale_after(60_000));
    desk.engine.advance_and_look(58_999);
    assert_eq!(desk.screen.titles().len(), 1);
    desk.engine.advance(1);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn a_countdown_outlives_the_time() {
    let desk = desk();
    let content = LiveContent {
        countdown_ms: Some(300_000),
        ..stale_after(60_000)
    };
    // The surface hides nothing, so it gets no countdown; the time counts it all the same.
    answered(&desk, &content);
    // Its end and a minute more, as in the Kotlin half.
    desk.engine.advance_and_look(358_999);
    assert_eq!(desk.screen.titles().len(), 1);
    desk.engine.advance(1);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}

#[test]
fn the_surface_gets_the_countdowns_time() {
    // Hidden, so the countdown itself is taken out, and shown, so it is not.
    for lock_screen in [LockScreen::Hidden, LockScreen::Shown] {
        let desk = desk();
        let content = LiveContent {
            countdown_ms: Some(300_000),
            lock_screen,
            ..stale_after(60_000)
        };
        answered(&desk, &content);
        let (_, posted) = desk.screen.posts().remove(0);
        assert_eq!(posted.stale_after_ms, 360_000, "{lock_screen:?}");
    }
}

#[test]
fn a_show_of_a_stale_one_says_removed() {
    let desk = desk();
    answered(&desk, &stale_after(60_000));
    desk.engine.advance(59_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(
        desk.counts().0,
        1,
        "its slot is taken until the app hears of it"
    );
    let show = desk.posted(1, "too late");
    assert_eq!(show.try_answer(), None);
    assert_eq!(desk.screen.posts().len(), 1);
    assert_eq!(desk.counts().0, 0);
    desk.engine.advance(1_000);
    assert_eq!(show.answer(), Ok(vec![3, 3]));
}

#[test]
fn an_end_of_a_stale_one_frees_its_slot() {
    let desk = desk();
    answered(&desk, &stale_after(60_000));
    desk.engine.advance(59_000);
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.end(1).answer(), Ok(Vec::new()));
    assert_eq!(desk.counts().0, 0);
}

#[test]
fn a_system_that_removes_them_is_left_alone() {
    let desk = Desk::swept();
    let show = desk.show(1, &stale_after(60_000));
    desk.driver.wait_for_calls();
    desk.engine.advance(1_000);
    assert_eq!(show.answer(), shown());
    // The thread ends with nothing to time.
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.take_ends(), []);
}

#[test]
fn a_show_under_way_is_not_stale() {
    let desk = desk();
    answered(&desk, &stale_after(60_000));
    let (came, go) = desk.screen.hold_next_show();
    desk.show(1, &stale_after(60_000));
    came.recv_timeout(HANG_GUARD).expect("the show runs");
    desk.engine.advance_and_look(59_000);
    assert_eq!(desk.screen.take_ends(), []);
    go.send(()).expect("the show waits");
    desk.driver.wait_for_calls();
    desk.engine.advance_and_look(1_000);
    assert_eq!(desk.screen.titles().len(), 1);
    assert_eq!(desk.screen.take_ends(), []);
}

#[test]
fn a_late_post_of_a_stale_one_goes() {
    let desk = desk();
    answered(&desk, &stale_after(60_000));
    desk.screen.lock().keeps_late = true;
    assert_eq!(desk.show(1, &titled("late")).answer(), Err(failure()));
    desk.engine.advance(59_000);
    desk.engine.wait_for_pace_end();
    desk.screen.land_late_post();
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.screen.titles(), []);
}
