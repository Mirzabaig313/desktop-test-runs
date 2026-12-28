//! When the app's one background task begins, what holds it, and that it always ends.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use super::{CHECK_MS, LINGER_MS, REST_MS};
use crate::names::Names;
use crate::notices::{Notice, NoticeError, Notices, Removal, SECOND_REMOVAL_MS, ShowAnswer};
use crate::owners::{Arrival, NoticeOwner, Presentation, Tap};
use crate::testing::{self, Asked, FakeCenter, LONG};

const FIRST: Names = Names::new("dev.framebind.first.", 4);
const SECOND: Names = Names::new("dev.framebind.second.", 4);

struct Silent;

impl NoticeOwner for Silent {
    fn present(&self, _arrival: Arrival) -> Presentation {
        Presentation::Nothing
    }

    fn tapped(&self, _tap: Tap) {}
}

fn plugin(center: &Arc<FakeCenter>, names: Names) -> Notices {
    plugin_within(center, names, LONG)
}

fn plugin_within(center: &Arc<FakeCenter>, names: Names, wait: Duration) -> Notices {
    testing::notices(center, names, Arc::new(Silent), wait).expect("there is room")
}

/// An iPhone, whose notifications are on their way for almost a second.
fn iphone() -> Arc<FakeCenter> {
    Arc::new(FakeCenter::with(|state| {
        state.gives_background_time = true;
        state.delivery_ms = 900;
    }))
}

/// How many tasks began, and how many are held.
fn tasks(center: &FakeCenter) -> (usize, usize) {
    center.read(|state| (state.tasks_begun, state.tasks_held))
}

fn show(notices: &Notices) {
    let shown = notices.show(1, true, &Notice::new("T"), || {});
    assert_eq!(shown, Ok(ShowAnswer::Shown));
}

fn end(notices: &Notices) -> Result<Removal, NoticeError> {
    notices.begin_removal(&[1]).finish()
}

#[test]
fn a_post_is_held_until_its_answer() {
    let center = iphone();
    center.read(|state| state.holds = Some(Asked::Post));
    let notices = plugin(&center, FIRST);
    std::thread::scope(|scope| {
        let shown = scope.spawn(|| show(&notices));
        center.wait_until(|state| state.asked.contains(&Asked::Post));
        center.pass_time(5_000);
        assert_eq!(tasks(&center), (1, 1));
        center.release();
        shown.join().expect("no panic");
    });
    center.pass_time(LINGER_MS - 1);
    assert_eq!(tasks(&center), (1, 1), "a call that follows finds it");
    center.pass_time(1);
    assert_eq!(tasks(&center), (1, 0));
}

/// The look that the first call left finds the second one running.
#[test]
fn a_running_call_outlasts_the_last_one() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    show(&notices);
    center.read(|state| state.holds = Some(Asked::Post));
    let asked = center.read(|state| state.asked.len());
    std::thread::scope(|scope| {
        let shown = scope.spawn(|| show(&notices));
        center.wait_until(|state| state.asked[asked..].contains(&Asked::Post));
        center.pass_time(5_000);
        assert_eq!(tasks(&center), (1, 1));
        center.release();
        shown.join().expect("no panic");
    });
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (1, 0));
}

/// What an app that locks as it leaves the screen relies on.
#[test]
fn a_removal_is_held_until_the_second() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    show(&notices);
    assert_eq!(end(&notices), Ok(Removal::Asked));
    center.pass_time(SECOND_REMOVAL_MS);
    assert_eq!(tasks(&center), (1, 1), "the second one is owed");
    assert_eq!(end(&notices), Ok(Removal::Done));
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (1, 0));
}

/// A half that schedules removes in two calls, on two threads.
#[test]
fn no_gap_is_between_two_calls() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    let after_ms = NonZeroU32::new(60_000).expect("not 0");
    let taken = notices.schedule(1, after_ms, &Notice::new("T"), || {});
    assert_eq!(taken, Ok(ShowAnswer::Shown));
    show(&notices);
    for expected in [Removal::Asked, Removal::Done] {
        let unscheduled = notices.begin_scheduled_removal(&[1]).finish();
        assert_eq!(unscheduled, Ok(Removal::Done));
        center.pass_time(LINGER_MS / 2);
        let removed = notices.begin_shown_removal(&[1]).finish();
        assert_eq!(removed, Ok(expected));
        center.pass_time(SECOND_REMOVAL_MS);
    }
    assert_eq!(tasks(&center), (1, 1));
    center.pass_time(LINGER_MS - SECOND_REMOVAL_MS);
    assert_eq!(tasks(&center), (1, 0));
}

#[test]
fn a_removal_that_failed_holds_it() {
    let center = iphone();
    let notices = plugin_within(&center, FIRST, Duration::from_millis(1));
    center.read(|state| state.holds = Some(Asked::List));
    assert_eq!(end(&notices), Err(NoticeError::NoAnswer));
    center.pass_time(20_000);
    assert_eq!(tasks(&center), (1, 1));
    center.release();
    assert_eq!(end(&notices), Ok(Removal::Done));
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (1, 0));
}

/// The half makes no second removal of what a newer show took the place of.
#[test]
fn a_newer_show_lets_go() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    show(&notices);
    assert_eq!(end(&notices), Ok(Removal::Asked));
    show(&notices);
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (1, 0));
}

#[test]
fn two_plugins_share_one_task() {
    let center = iphone();
    let [first, second] = [FIRST, SECOND].map(|names| plugin(&center, names));
    for notices in [&first, &second] {
        show(notices);
        assert_eq!(end(notices), Ok(Removal::Asked));
    }
    center.pass_time(SECOND_REMOVAL_MS);
    assert_eq!(end(&first), Ok(Removal::Done));
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (1, 1), "the other one's second is owed");
    assert_eq!(end(&second), Ok(Removal::Done));
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (1, 0));
}

/// The system ends an app that keeps a task whose time is over.
#[test]
fn a_task_ends_as_its_time_does() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    show(&notices);
    assert_eq!(end(&notices), Ok(Removal::Asked));
    assert_eq!(center.expire_background_time(), 0);
    // The app runs again much later, and its half makes the second removal.
    center.pass_time(REST_MS);
    assert_eq!(end(&notices), Ok(Removal::Done));
    assert_eq!(tasks(&center), (2, 1));
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (2, 0));
}

/// The half tries a removal that fails again a second after the system took the time back. A task
/// for that would never be told of its end, and the app would be killed with it.
#[test]
fn no_task_begins_soon_after_an_expiry() {
    let center = iphone();
    let notices = plugin_within(&center, FIRST, Duration::from_millis(1));
    center.read(|state| state.holds = Some(Asked::List));
    assert_eq!(end(&notices), Err(NoticeError::NoAnswer));
    assert_eq!(center.expire_background_time(), 0);
    for after_ms in [1_000, 2_000, 4_000] {
        center.pass_time(after_ms);
        assert_eq!(end(&notices), Err(NoticeError::NoAnswer));
        assert_eq!(center.expire_background_time(), 0, "the app is not killed");
        assert_eq!(tasks(&center), (1, 0));
    }
    // The removal is made without one, and asks for one again when the time is long over.
    center.release();
    assert_eq!(end(&notices), Ok(Removal::Done));
    assert_eq!(tasks(&center), (1, 0));
    center.pass_time(REST_MS);
    assert_eq!(end(&notices), Ok(Removal::Done));
    assert_eq!(tasks(&center), (2, 1));
    assert_eq!(center.expire_background_time(), 0);
}

/// The app's own task, for an upload say, ran out, and nobody here heard of it.
#[test]
fn no_task_is_kept_when_the_apps_time_is_almost_over() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    for (left_ms, held) in [(Some(4_000), 0), (Some(REST_MS - 1), 0), (Some(REST_MS), 1)] {
        center.read(|state| state.background_left_ms = left_ms);
        show(&notices);
        assert_eq!(tasks(&center).1, held, "{left_ms:?}");
        assert_eq!(center.read(|state| state.posted.len()), 1);
        center.read(|state| state.posted.clear());
    }
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (3, 0));
}

/// On a busy phone the system's word comes too late, or never, and the app is killed over the task.
#[test]
fn a_task_is_let_go_before_the_time_is_over() {
    let center = iphone();
    center.read(|state| state.background_left_ms = Some(u32::MAX));
    let notices = plugin(&center, FIRST);
    show(&notices);
    drop(notices.begin_removal(&[1]));
    for left_ms in [25_000, 20_000, REST_MS] {
        center.read(|state| state.background_left_ms = Some(left_ms));
        center.pass_time(CHECK_MS);
        assert_eq!(tasks(&center), (1, 1), "{left_ms}");
    }
    center.read(|state| state.background_left_ms = Some(REST_MS - 1));
    center.pass_time(CHECK_MS);
    assert_eq!(tasks(&center), (1, 0), "nobody told that the time is over");
    // What is owed is made all the same, and the app in front again holds one.
    assert_eq!(end(&notices), Ok(Removal::Done));
    assert_eq!(tasks(&center).1, 0);
    center.read(|state| state.background_left_ms = Some(u32::MAX));
    show(&notices);
    assert_eq!(tasks(&center).1, 1);
}

/// The rest counts the time that the device is awake, which can be hours later by the clock.
#[test]
fn an_app_that_came_back_may_hold_again() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    show(&notices);
    center.expire_background_time();
    assert!(!notices.may_hold_app());
    center.come_to_front();
    assert!(notices.may_hold_app());
}

/// Live Updates' Swift side has background tasks of its own.
#[test]
fn an_expiry_of_someone_elses_counts() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    assert!(notices.may_hold_app());
    notices.background_time_ended();
    assert!(!notices.may_hold_app());
    show(&notices);
    assert_eq!(tasks(&center), (0, 0));
    center.pass_time(REST_MS);
    assert!(notices.may_hold_app());
    show(&notices);
    assert_eq!(tasks(&center), (1, 1));
}

#[test]
fn a_task_that_is_over_at_once_ends() {
    let center = iphone();
    center.read(|state| state.expires_at_once = true);
    let notices = plugin(&center, FIRST);
    show(&notices);
    assert_eq!(tasks(&center), (1, 0));
}

/// A half that panicked, say: the removal was begun, and nothing says how it ended.
#[test]
fn a_removal_that_nobody_finishes_holds_it() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    drop(notices.begin_removal(&[1]));
    center.pass_time(5_000);
    assert_eq!(tasks(&center), (1, 1));
    assert_eq!(center.expire_background_time(), 0);
}

#[test]
fn a_system_that_gives_no_time_is_not_waited_for() {
    let center = Arc::new(FakeCenter::new());
    let notices = plugin(&center, FIRST);
    show(&notices);
    assert_eq!(end(&notices), Ok(Removal::Done));
    assert_eq!(tasks(&center), (0, 0));
    center.read(|state| {
        state.gives_background_time = true;
        state.is_available = false;
    });
    assert_eq!(end(&notices), Ok(Removal::Done), "with no center");
    assert_eq!(tasks(&center), (0, 0));
}

/// Nothing of it can come, so nobody removes anything after it.
#[test]
fn a_refused_post_lets_go() {
    let center = iphone();
    center.read(|state| state.status = 1);
    let notices = plugin(&center, FIRST);
    let refused = notices.show(1, true, &Notice::new("T"), || {});
    assert_eq!(refused, Ok(ShowAnswer::NotificationsOff));
    assert_eq!(tasks(&center), (1, 1));
    center.pass_time(LINGER_MS);
    assert_eq!(tasks(&center), (1, 0));
}

/// On a busy iPhone the first question alone can take longer than the task before it lasts.
#[test]
fn a_task_begins_before_anything_is_asked() {
    let center = iphone();
    let notices = plugin(&center, FIRST);
    let _removal = notices.begin_removal(&[1]);
    assert_eq!(center.read(|state| state.asked_before_a_task), 0);
}
