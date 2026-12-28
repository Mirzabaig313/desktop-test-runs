//! The Live Activity: when a live update is one, what the Swift code gets of it, and what its
//! answers become.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use framebind_core::Rgba;
use framebind_core::plugin::PluginError;
use framebind_notice_center::testing::{Asked, FakeCenter};
use framebind_plugin_live_update::platform::{
    ACCESS, LiveSurface, OPEN_PROMOTION_SETTINGS, PostedContent, Removal, SHOW,
};
use framebind_plugin_live_update::{Point, Progress, Segment};

use super::fake::{FakeActivities, ShownActivity};
use super::{
    HIDDEN, LONG, SHOWN, UNLESS_HIDDEN, answer, driver, driver_within, end_all, full, post,
    show_reply, surface,
};
use crate::activity::{
    ACCESS_OFF, ACCESS_ON, ANSWER_DONE, ANSWER_OUT_OF_TIME, ANSWER_REMOVED, ANSWER_UNAVAILABLE,
    ActivityContent, PROGRESS_DETERMINATE, PROGRESS_INDETERMINATE, PROGRESS_JOURNEY, PROGRESS_NONE,
};

fn fakes(access: i32) -> (Arc<FakeCenter>, Arc<FakeActivities>) {
    let activities = FakeActivities::with(|state| state.access = access);
    (Arc::new(FakeCenter::new()), Arc::new(activities))
}

/// What the Swift code gets of a full live update with this lock screen mode.
fn shown_with(lock_screen: &[u8]) -> ShownActivity {
    let (center, activities) = fakes(ACCESS_ON);
    let reply = show_reply(&driver(&center, Some(&activities)), full(1, lock_screen));
    assert_eq!(reply, [0, 0], "shown and promoted");
    assert!(center.read(|state| state.posted.is_empty()), "not twice");
    activities.read(|state| state.shown.remove(0))
}

/// A hidden live update's activity.
fn title_and_progress() -> ShownActivity {
    ShownActivity {
        slot: 0,
        is_first: true,
        title: "T".to_owned(),
        text: None,
        chip_text: None,
        public_form: None,
        progress: (PROGRESS_DETERMINATE, 40, 100),
        segments: Vec::new(),
        points: Vec::new(),
        countdown_ms: None,
        stale_after_ms: 120_000,
    }
}

#[test]
fn a_hidden_one_hands_over_title_and_progress() {
    assert_eq!(shown_with(HIDDEN), title_and_progress());
}

#[test]
fn a_public_form_goes_beside_the_content() {
    let both_forms = ShownActivity {
        text: Some("B".to_owned()),
        chip_text: Some("C".to_owned()),
        public_form: Some(Some("P".to_owned())),
        ..title_and_progress()
    };
    assert_eq!(shown_with(UNLESS_HIDDEN), both_forms);
    let app_name = shown_with(&[1, 0]);
    assert_eq!(app_name.public_form, Some(None), "the app's name");
}

#[test]
fn a_shown_one_hands_over_everything() {
    let everything = ShownActivity {
        text: Some("B".to_owned()),
        chip_text: Some("C".to_owned()),
        countdown_ms: Some(5_000),
        ..title_and_progress()
    };
    assert_eq!(shown_with(SHOWN), everything);
}

#[test]
fn each_progress_has_its_numbers() {
    let journey = Progress::Journey {
        value: 5,
        segments: vec![
            Segment {
                length: 10,
                color: Rgba(1, 2, 3, 4),
            },
            Segment {
                length: 20,
                color: Rgba(255, 0, 0, 255),
            },
        ],
        points: vec![Point {
            position: 7,
            color: Rgba(0, 0, 0, 255),
        }],
    };
    let expected = [
        (Progress::None, (PROGRESS_NONE, 0, 0)),
        (Progress::Indeterminate, (PROGRESS_INDETERMINATE, 0, 0)),
        (journey, (PROGRESS_JOURNEY, 5, 30)),
    ];
    for (progress, numbers) in expected {
        let mut content = PostedContent::new("T");
        content.progress = std::borrow::Cow::Owned(progress);
        let activity = ActivityContent::of(&content);
        let given = (
            activity.progress_kind,
            activity.progress_value,
            activity.progress_max,
        );
        assert_eq!(given, numbers);
        let marks = [&activity.segments, &activity.points].map(|marks| {
            let pairs = marks.iter().map(|mark| (mark.at, mark.color));
            pairs.collect::<Vec<_>>()
        });
        if activity.progress_kind == PROGRESS_JOURNEY {
            let segments = vec![(10, 0x0102_0304), (20, 0xff00_00ff)];
            assert_eq!(marks, [segments, vec![(7, 0x0000_00ff)]]);
        } else {
            assert_eq!(marks, [vec![], vec![]]);
        }
    }
}

#[test]
fn access_says_whether_activities_are_on() {
    for (code, promotion) in [(0, 2), (ACCESS_OFF, 1), (ACCESS_ON, 0), (-1, 2), (99, 2)] {
        let (center, activities) = fakes(code);
        let access = answer(&driver(&center, Some(&activities)), ACCESS, Vec::new());
        assert_eq!(access, Ok(vec![1, promotion, 0, 0, 0, 0]));
    }
}

#[test]
fn an_activity_needs_no_notification_permission() {
    let (center, activities) = fakes(ACCESS_ON);
    center.read(|state| state.status = 1);
    let reply = show_reply(&driver(&center, Some(&activities)), full(1, SHOWN));
    assert_eq!(reply, [0, 0]);
}

#[test]
fn without_activities_a_notification_shows() {
    for (code, promotion) in [(0, 3), (ACCESS_OFF, 2), (99, 3)] {
        let (center, activities) = fakes(code);
        let reply = show_reply(&driver(&center, Some(&activities)), full(1, SHOWN));
        assert_eq!(reply, [0, promotion]);
        assert_eq!(center.read(|state| state.posted.len()), 1);
        assert!(activities.read(|state| state.shown.is_empty()));
    }
}

/// The app has no entitlement for one, say: ActivityKit tells it at the start alone.
#[test]
fn a_refused_activity_becomes_a_notification() {
    let (center, activities) = fakes(ACCESS_ON);
    activities.read(|state| state.show_answer = ANSWER_UNAVAILABLE);
    let driver = driver(&center, Some(&activities));
    assert_eq!(show_reply(&driver, full(1, SHOWN)), [0, 3], "not promoted");
    assert_eq!(center.read(|state| state.posted.len()), 1);
}

#[test]
fn a_refused_one_keeps_its_notification() {
    let (center, activities) = fakes(ACCESS_ON);
    activities.read(|state| state.show_answer = ANSWER_UNAVAILABLE);
    let driver = driver(&center, Some(&activities));
    let _first = post(&driver, full(1, SHOWN));
    // ActivityKit would take it now.
    activities.read(|state| state.show_answer = ANSWER_DONE);
    let _later = post(&driver, full(1, SHOWN));
    let banners = center.read(|state| state.posted.iter().map(|p| p.is_first).collect::<Vec<_>>());
    assert_eq!(banners, [true, false]);
    assert_eq!(activities.read(|state| state.shown.len()), 1);
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert!(center.read(|state| state.list.is_empty()));
}

/// The user turned them off between the look and the start.
#[test]
fn a_refusal_says_that_activities_are_off() {
    let (center, activities) = fakes(ACCESS_ON);
    activities.read(|state| {
        state.show_answer = ANSWER_UNAVAILABLE;
        state.access_after_a_show = Some(ACCESS_OFF);
    });
    let reply = show_reply(&driver(&center, Some(&activities)), full(1, SHOWN));
    assert_eq!(reply, [0, 2]);
    assert_eq!(center.read(|state| state.posted.len()), 1);
}

#[test]
fn a_refused_one_needs_the_permission_to_post() {
    let (center, activities) = fakes(ACCESS_ON);
    center.read(|state| state.status = 1);
    activities.read(|state| state.show_answer = ANSWER_UNAVAILABLE);
    let reply = show_reply(&driver(&center, Some(&activities)), full(1, SHOWN));
    assert_eq!(reply, [1, 3], "the app is told that notifications are off");
}

/// The notification that took the place of a refused activity lands after its show gave up.
#[test]
fn a_refused_ones_late_notification_is_ended() {
    let (center, activities) = fakes(ACCESS_ON);
    activities.read(|state| state.show_answer = ANSWER_UNAVAILABLE);
    center.read(|state| {
        state.holds = Some(Asked::Post);
        state.takes_posts_late = true;
    });
    let driver = driver_within(&center, Some(&activities), Duration::from_millis(20));
    let show = driver.call(SHOW, full(1, SHOWN));
    assert!(matches!(show.answer(), Err(PluginError::Plugin { .. })));
    let removals = center.read(|state| state.removed.len());
    center.release();
    center.wait_until(|state| state.removed.len() > removals);
    assert!(center.read(|state| state.list.is_empty()));
}

#[test]
fn a_live_update_keeps_its_form() {
    for (first, then) in [(ACCESS_ON, ACCESS_OFF), (ACCESS_OFF, ACCESS_ON)] {
        let (center, activities) = fakes(first);
        let driver = driver(&center, Some(&activities));
        let _first = post(&driver, full(1, SHOWN));
        activities.read(|state| state.access = then);
        let _second = post(&driver, full(1, SHOWN));
        let shows = activities.read(|state| state.shown.len());
        let posts = center.read(|state| state.posted.len());
        let expected = if first == ACCESS_ON { (2, 0) } else { (0, 2) };
        assert_eq!((shows, posts), expected);
    }
}

#[test]
fn a_dismissed_activity_is_removed() {
    let (center, activities) = fakes(ACCESS_ON);
    activities.read(|state| state.show_answer = ANSWER_REMOVED);
    let driver = driver(&center, Some(&activities));
    let _show = post(&driver, full(1, SHOWN));
    let ended = activities.read(|state| state.ended.clone());
    assert_eq!(ended, [None, Some(0)], "the sweep, then the slot at once");
    let reply = show_reply(&driver, full(2, SHOWN));
    assert_eq!(reply, [3, 0]);
}

#[test]
fn an_unknown_answer_is_a_failure() {
    for answer in [0, 3, -1, 99] {
        let (center, activities) = fakes(ACCESS_ON);
        activities.read(|state| state.show_answer = answer);
        let driver = driver(&center, Some(&activities));
        let show = driver.call(SHOW, full(1, SHOWN));
        assert!(matches!(show.answer(), Err(PluginError::Plugin { .. })));
    }
}

#[test]
fn a_late_activity_is_ended() {
    let (center, activities) = fakes(ACCESS_ON);
    activities.read(|state| state.holds_shows = true);
    let driver = driver_within(&center, Some(&activities), Duration::ZERO);
    let show = driver.call(SHOW, full(1, SHOWN));
    assert!(matches!(show.answer(), Err(PluginError::Plugin { .. })));
    let ends = activities.read(|state| state.ended.len());
    let late = activities.read(|state| state.held.remove(0));
    late(ANSWER_DONE);
    activities.wait_until(|state| state.ended.len() > ends);
    assert_eq!(activities.read(|state| state.ended[ends]), Some(0));
}

#[test]
fn an_end_reaches_both_places() {
    let (center, activities) = fakes(ACCESS_ON);
    let surface = surface(&center, Some(&activities), LONG);
    assert_eq!(surface.end(2), Ok(Removal::Done));
    assert_eq!(surface.end_all(), Ok(Removal::Done));
    assert_eq!(
        activities.read(|state| state.ended.clone()),
        [Some(2), None]
    );
    let removed = center.read(|state| state.removed.clone());
    assert_eq!(removed, [vec![2], vec![0, 1, 2, 3]]);
}

#[test]
fn an_end_is_done_when_both_are() {
    let (center, activities) = fakes(ACCESS_ON);
    let surface = surface(&center, Some(&activities), LONG);
    // 3 is no answer of an end: an activity that is known to be on screen is a failure.
    for answer in [
        0,
        ANSWER_REMOVED,
        3,
        ANSWER_UNAVAILABLE,
        ANSWER_OUT_OF_TIME,
        99,
    ] {
        activities.read(|state| state.end_answer = answer);
        let removals = center.read(|state| state.removed.len());
        assert!(surface.end(0).is_err(), "answer {answer}");
        let removed = center.read(|state| state.removed.len());
        assert_eq!(removed, removals + 1, "the notification goes all the same");
    }
}

/// The system took the end's background task back. The retry a second later begins none: the system
/// would kill the app with it.
#[test]
fn an_end_that_ran_out_of_time_holds_no_app_again() {
    let (center, activities) = fakes(ACCESS_ON);
    center.read(|state| state.gives_background_time = true);
    activities.read(|state| state.end_answer = ANSWER_OUT_OF_TIME);
    let surface = surface(&center, Some(&activities), LONG);
    assert!(surface.end_all().is_err());
    let begun = center.read(|state| state.tasks_begun);
    center.pass_time(2_000);
    activities.read(|state| state.end_answer = ANSWER_DONE);
    assert_eq!(surface.end_all(), Ok(Removal::Done));
    assert_eq!(center.read(|state| state.tasks_begun), begun);
    center.pass_time(10_000);
    assert_eq!(surface.end_all(), Ok(Removal::Done));
    assert_eq!(
        activities.read(|state| state.held_app.clone()),
        [true, false, true]
    );
    assert_eq!(center.read(|state| state.tasks_begun), begun + 1);
}

/// The notifications' own task ran out, and the next end is an activity's.
#[test]
fn an_expiry_of_the_centers_counts_for_activities() {
    let (center, activities) = fakes(ACCESS_ON);
    center.read(|state| state.gives_background_time = true);
    let surface = surface(&center, Some(&activities), LONG);
    assert_eq!(surface.end(0), Ok(Removal::Done));
    center.expire_background_time();
    assert_eq!(surface.end(0), Ok(Removal::Done));
    assert_eq!(
        activities.read(|state| state.held_app.clone()),
        [true, false]
    );
}

#[test]
fn the_settings_page_opens_on_an_iphone() {
    let (center, activities) = fakes(ACCESS_OFF);
    let driver = driver(&center, Some(&activities));
    let opened = answer(&driver, OPEN_PROMOTION_SETTINGS, Vec::new());
    assert_eq!(opened, Ok(vec![1]));
    assert_eq!(activities.read(|state| state.settings_opened), 1);
}

#[test]
fn an_end_all_behind_a_show_ends_it() {
    let (center, activities) = fakes(ACCESS_ON);
    let driver = driver(&center, Some(&activities));
    let show = driver.call(SHOW, full(1, SHOWN));
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert_eq!(show.answer(), Ok(vec![0, 0]));
    assert_eq!(activities.read(|state| state.ended.clone()), [None, None]);
}

/// The engine gives a hidden live update's title and progress only; the activity does not rely on
/// it.
#[test]
fn a_hidden_activity_drops_the_rest() {
    let mut content = PostedContent::new("T");
    content.text = Some("B");
    content.chip_text = Some("C");
    content.countdown_ms = Some(5_000);
    let activity = ActivityContent::of(&content);
    assert_eq!((activity.text, activity.chip_text), (None, None));
    assert_eq!((activity.countdown_ms, activity.public_form), (None, None));
}

/// Apple cannot keep one off, so the engine strips a hidden live update for every Apple system.
#[test]
fn no_surface_keeps_off_the_lock_screen() {
    let (center, activities) = fakes(ACCESS_ON);
    assert!(!surface(&center, Some(&activities), LONG).keeps_off_lock_screen());
    assert!(!surface(&center, None, LONG).keeps_off_lock_screen());
}

/// Neither removal waits for the other, and an end that gives up forgets its call.
#[test]
fn a_silent_activitykit_holds_no_notification() {
    let (center, activities) = fakes(ACCESS_ON);
    activities.read(|state| state.holds_ends = true);
    let surface = surface(&center, Some(&activities), LONG);
    std::thread::scope(|scope| {
        let end = scope.spawn(|| surface.end_all());
        // Both were asked while ActivityKit says nothing.
        activities.wait_until(|state| state.ended.len() == 1);
        center.wait_until(|state| state.removed.len() == 1);
        let done = activities.read(|state| state.held.remove(0));
        done(ANSWER_DONE);
        assert_eq!(end.join().expect("no panic"), Ok(Removal::Done));
    });
}

#[test]
fn a_silent_center_holds_no_activity() {
    let (center, activities) = fakes(ACCESS_ON);
    center.read(|state| state.holds = Some(Asked::List));
    let surface = surface(&center, Some(&activities), LONG);
    std::thread::scope(|scope| {
        let end = scope.spawn(|| surface.end(1));
        center.wait_until(|state| state.removed.len() == 1);
        activities.wait_until(|state| state.ended.len() == 1);
        center.release();
        assert_eq!(end.join().expect("no panic"), Ok(Removal::Done));
    });
}

#[test]
fn an_end_that_gives_up_is_forgotten() {
    let (center, activities) = fakes(ACCESS_ON);
    activities.read(|state| state.holds_ends = true);
    let surface = surface(&center, Some(&activities), Duration::ZERO);
    assert!(surface.end(0).is_err());
    let forgotten = activities.read(|state| Arc::clone(&state.forgotten));
    assert_eq!(forgotten.load(Ordering::SeqCst), 1);
}

/// The engine makes a removal again by itself, for as long as an activity is on screen.
#[test]
fn an_activity_still_on_screen_fails_the_end_all() {
    let (center, activities) = fakes(ACCESS_ON);
    // An older Swift side's "asked", which is no answer.
    activities.read(|state| state.end_answer = 3);
    let driver = driver(&center, Some(&activities));
    assert!(end_all(&driver).answer().is_err());
    let asked = activities.read(|state| state.ended.len());
    activities.wait_until(|state| state.ended.len() > asked);
}

#[test]
fn a_closed_half_starts_no_activity() {
    let (center, activities) = fakes(ACCESS_ON);
    let surface = surface(&center, Some(&activities), LONG);
    surface.notices.close();
    let half = crate::half::LiveUpdateHalf::with_surface(Some(surface));
    let driver = framebind_test::plugin::half::HalfDriver::new(Arc::new(half));
    assert!(driver.call(SHOW, full(1, SHOWN)).answer().is_err());
    assert!(activities.read(|state| state.shown.is_empty()));
}
