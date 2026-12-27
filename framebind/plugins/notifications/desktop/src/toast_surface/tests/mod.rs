//! The surface over a Windows of the tests' own: each method alone, then under the engine with the
//! plugin's vectors and with random orders of calls.

use framebind_plugin_notifications::platform::testing::{LateEnd, late_post};
use framebind_plugin_notifications::platform::{
    NoticeEngine, PostedLockScreen, PostedNotification,
};

use super::*;
use fake::{Call, FakeWindows, Notice};

pub(crate) mod fake;
mod orders;
mod vectors;

fn id(number: u32) -> NotificationId {
    NotificationId::new(number)
}

/// The sink of an engine that is over, for a surface whose taps nobody looks at.
pub(crate) fn closed_sink() -> TapSink {
    let mut sink = None;
    drop(NoticeEngine::new(|taps| {
        sink = Some(taps.clone());
        ToastSurface::new(FakeWindows::new(), taps)
    }));
    sink.expect("the engine made its surface")
}

fn surface_on(windows: &FakeWindows) -> Surface {
    ToastSurface::new(windows.clone(), closed_sink())
}

fn windows() -> (FakeWindows, Surface) {
    let windows = FakeWindows::new();
    let surface = surface_on(&windows);
    (windows, surface)
}

/// A notification whose text a locked screen may show.
fn posted(title: &str) -> PostedNotification<'_> {
    let mut posted = PostedNotification::new(title);
    posted.text = Some("the text");
    posted.lock_screen = PostedLockScreen::Shown;
    posted
}

type Surface = ToastSurface<FakeWindows>;

fn show(surface: &Surface, number: u32, title: &str) -> Result<PostAnswer, SurfaceError> {
    surface.show(id(number), &posted(title), late_post().0)
}

fn schedule(surface: &Surface, number: u32, title: &str) -> Result<PostAnswer, SurfaceError> {
    surface.schedule(id(number), 60_000, &posted(title), late_post().0)
}

fn titles(windows: &FakeWindows) -> Vec<(u32, String)> {
    windows.titles()
}

fn at(number: u32, title: &str) -> (u32, String) {
    (number, title.to_owned())
}

#[test]
fn a_show_registers_the_app_and_posts() {
    let (windows, surface) = windows();
    let (late, ends) = late_post();
    let answer = surface.show(id(3), &posted("one"), late);
    assert_eq!(answer, Ok(PostAnswer::Taken));
    let center = windows.with(|state| state.center.clone());
    let notice = Notice {
        id: 3,
        title: "one".to_owned(),
        text: Some("the text".to_owned()),
        is_silent: false,
        launch: "1;3;0".to_owned(),
    };
    assert_eq!(center, [notice]);
    assert_eq!(windows.registry().all().len(), 4, "both keys are there");
    assert_eq!(ends.try_recv(), Ok(LateEnd::Dropped), "nothing is late");
}

/// The keys come with the first notification and with nothing else.
#[test]
fn only_a_post_writes_to_the_registry() {
    let (windows, surface) = windows();
    assert_eq!(surface.access(), Ok(PermissionState::Granted));
    assert!(surface.abilities().schedules_while_closed);
    assert_eq!(surface.open_settings(), Ok(true));
    surface.remove_scheduled(&every_id()).expect("removed");
    surface.remove_shown(&every_id()).expect("removed");
    surface.remove_shown(&[id(1)]).expect("removed");
    windows.with(|state| state.is_on = false);
    assert_eq!(show(&surface, 1, "one"), Ok(PostAnswer::NotificationsOff));
    let refused = schedule(&surface, 1, "one");
    assert_eq!(refused, Ok(PostAnswer::NotificationsOff));
    assert_eq!(windows.registry().all(), []);
    windows.with(|state| state.is_on = true);
    assert_eq!(schedule(&surface, 1, "one"), Ok(PostAnswer::Taken));
    assert_eq!(windows.registry().all().len(), 4);
}

#[test]
fn a_registry_that_refuses_fails_the_post() {
    let (windows, surface) = windows();
    *windows.registry().refuses_after.lock().expect("free") = Some(0);
    assert_eq!(show(&surface, 1, "one"), Err(SurfaceError::Failed));
    assert_eq!(schedule(&surface, 1, "one"), Err(SurfaceError::Failed));
    assert_eq!(titles(&windows), []);
    assert_eq!(windows.with(|state| state.schedule.len()), 0);
}

#[test]
fn a_program_with_no_path_posts_nothing() {
    let (windows, surface) = windows();
    windows.with(|state| state.path = None);
    assert_eq!(show(&surface, 1, "one"), Err(SurfaceError::Failed));
    assert_eq!(titles(&windows), []);
}

/// A window can come after the first notification, and the UI thread is asked for a title once.
#[test]
fn the_title_is_asked_for_until_there_is_one() {
    let (windows, surface) = windows();
    windows.with(|state| state.title = None);
    show(&surface, 1, "one").expect("shown");
    let name = || {
        let all = windows.registry().all();
        let name =
            |(_, value, _): &&(_, Option<String>, _)| value.as_deref() == Some("DisplayName");
        all.iter().find(name).expect("a name").2.clone()
    };
    assert_eq!(name(), "notes");
    windows.with(|state| state.title = Some("My notes".to_owned()));
    show(&surface, 1, "two").expect("shown");
    show(&surface, 1, "three").expect("shown");
    assert_eq!(name(), "My notes");
    assert_eq!(windows.with(|state| state.title_reads), 2);
}

#[test]
fn an_app_id_over_128_is_unavailable() {
    let too_long = "a".repeat(129);
    for app_id in [None, Some(too_long), Some(r"a\b".to_owned())] {
        let (windows, surface) = windows();
        windows.with(|state| state.app_id = app_id);
        assert_eq!(surface.access(), Err(SurfaceError::Unavailable));
        assert_eq!(show(&surface, 1, "one"), Err(SurfaceError::Unavailable));
        let refused = schedule(&surface, 1, "one");
        assert_eq!(refused, Err(SurfaceError::Unavailable));
        assert_eq!(surface.abilities(), SystemAbilities::none());
        assert!(!surface.can_schedule());
        // Nothing can be there, so nothing is owed.
        assert_eq!(surface.remove_shown(&every_id()), Ok(Removal::Done));
        assert_eq!(surface.remove_scheduled(&every_id()), Ok(()));
        assert_eq!(windows.with(|state| state.calls.len()), 0);
        assert_eq!(windows.registry().all(), []);
    }
}

#[test]
fn the_abilities_are_windows_own() {
    let (_, surface) = windows();
    let abilities = surface.abilities();
    assert!(abilities.schedules_while_closed && surface.can_schedule());
    assert!(abilities.reports_when_off);
    assert!(!abilities.asks_permission);
}

#[test]
fn access_follows_the_users_setting() {
    let (windows, surface) = windows();
    assert_eq!(surface.access(), Ok(PermissionState::Granted));
    windows.with(|state| state.is_on = false);
    assert_eq!(surface.access(), Ok(PermissionState::Blocked));
    windows.with(|state| state.refused = Some(Call::IsOn));
    assert_eq!(surface.access(), Err(SurfaceError::Failed));
}

#[test]
fn settings_that_do_not_open_are_an_error() {
    let (windows, surface) = windows();
    windows.with(|state| state.refused = Some(Call::OpenSettings));
    assert_eq!(surface.open_settings(), Err(SurfaceError::Failed));
}

#[test]
fn a_second_show_takes_the_place_of_the_first() {
    let (windows, surface) = windows();
    for (number, title) in [(1, "one"), (2, "two"), (1, "three")] {
        assert_eq!(show(&surface, number, title), Ok(PostAnswer::Taken));
    }
    assert_eq!(titles(&windows), [at(1, "three"), at(2, "two")]);
}

#[test]
fn a_refused_toast_is_a_failed_show() {
    let (windows, surface) = windows();
    for call in [Call::IsOn, Call::Show] {
        windows.with(|state| state.refused = Some(call));
        assert_eq!(show(&surface, 1, "one"), Err(SurfaceError::Failed));
    }
    for call in [Call::IsOn, Call::Unschedule, Call::Schedule] {
        windows.with(|state| state.refused = Some(call));
        assert_eq!(schedule(&surface, 1, "one"), Err(SurfaceError::Failed));
    }
    assert_eq!(titles(&windows), []);
    assert_eq!(windows.with(|state| state.schedule.len()), 0);
}

#[test]
fn a_second_schedule_takes_the_place_of_the_first() {
    let (windows, surface) = windows();
    show(&surface, 1, "shown").expect("shown");
    for (number, title) in [(1, "one"), (2, "two"), (1, "three")] {
        assert_eq!(schedule(&surface, number, title), Ok(PostAnswer::Taken));
    }
    let waiting = |windows: &FakeWindows| {
        windows.with(|state| {
            let each = state.schedule.iter();
            each.map(|(notice, _)| at(notice.id, &notice.title))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(waiting(&windows), [at(2, "two"), at(1, "three")]);
    assert_eq!(titles(&windows), [at(1, "shown")], "it stays until then");
    windows.with(|state| state.pass(60_000));
    assert_eq!(titles(&windows), [at(1, "three"), at(2, "two")]);
}

#[test]
fn a_removal_takes_its_ids_alone() {
    let (windows, surface) = windows();
    for number in [1, 2, 3] {
        show(&surface, number, "shown").expect("shown");
        schedule(&surface, number, "later").expect("scheduled");
    }
    assert_eq!(surface.remove_shown(&[id(1), id(3)]), Ok(Removal::Asked));
    assert_eq!(titles(&windows), [at(2, "shown")]);
    assert_eq!(windows.with(|state| state.schedule.len()), 3);
    assert_eq!(surface.remove_scheduled(&[id(1), id(3)]), Ok(()));
    let left = windows.with(|state| state.schedule[0].0.id);
    assert_eq!((left, windows.with(|state| state.schedule.len())), (2, 1));
    assert_eq!(titles(&windows), [at(2, "shown")]);
}

/// A new run knows of nothing, and a clear names every id there is.
#[test]
fn a_clear_reaches_an_earlier_runs_toasts() {
    let (windows, surface) = windows();
    for number in 0..MAX_NOTIFICATIONS {
        show(&surface, number, "shown").expect("shown");
        schedule(&surface, number, "later").expect("scheduled");
    }
    drop(surface);
    let surface = surface_on(&windows);
    assert_eq!(surface.remove_scheduled(&every_id()), Ok(()));
    assert_eq!(surface.remove_shown(&every_id()), Ok(Removal::Asked));
    assert_eq!(titles(&windows), []);
    assert_eq!(windows.with(|state| state.schedule.len()), 0);
}

#[test]
fn a_refused_removal_still_asks_for_the_others() {
    let (windows, surface) = windows();
    windows.with(|state| state.refused = Some(Call::Remove));
    let removal = surface.remove_shown(&[id(1), id(2), id(3)]);
    assert_eq!(removal, Err(SurfaceError::Failed));
    assert_eq!(windows.with(|state| state.calls.clone()), [Call::Remove; 3]);
}

#[test]
fn a_late_removal_is_waited_for() {
    let (windows, surface) = windows();
    show(&surface, 1, "one").expect("shown");
    windows.with(|state| state.removal_ms = 300);
    assert_eq!(surface.remove_shown(&[id(1)]), Ok(Removal::Asked));
    assert_eq!(titles(&windows), []);
    assert_eq!(windows.with(|state| state.paused_ms), 300);
}

#[test]
fn a_removal_that_does_nothing_fails_after_2_seconds() {
    let (windows, surface) = windows();
    show(&surface, 1, "one").expect("shown");
    schedule(&surface, 1, "later").expect("scheduled");
    windows.with(|state| state.removals_ignored = u32::MAX);
    for removal in [
        surface.remove_shown(&[id(1)]).map(drop),
        surface.remove_scheduled(&[id(1)]),
    ] {
        assert_eq!(removal, Err(SurfaceError::Failed));
    }
    assert_eq!(windows.with(|state| state.paused_ms), 2 * 2_000);
}

/// The time counts, and not the looks: every call of the app waits behind it.
#[test]
fn slow_looks_do_not_stretch_a_removal() {
    let (windows, surface) = windows();
    show(&surface, 1, "one").expect("shown");
    windows.with(|state| {
        state.removals_ignored = u32::MAX;
        state.call_ms = 400;
        state.calls.clear();
    });
    let removal = surface.remove_shown(&[id(1)]);
    assert_eq!(removal, Err(SurfaceError::Failed));
    let looks = windows.with(|state| {
        state
            .calls
            .iter()
            .filter(|call| **call == Call::Shown)
            .count()
    });
    // The fifth ends 2,100 ms after the first began.
    assert_eq!(looks, 5);
}

/// Removes what `number` has scheduled and shows, as the engine does for one show.
fn engine_show(surface: &Surface, number: u32, title: &str) -> Result<PostAnswer, SurfaceError> {
    surface.remove_scheduled(&[id(number)])?;
    show(surface, number, title)
}

/// The scheduler took the old one, and brings it behind the show.
#[test]
fn a_newer_show_waits_for_one_that_came_due() {
    let (windows, surface) = windows();
    schedule(&surface, 1, "old").expect("scheduled");
    windows.with(|state| {
        state.landing_ms = 900;
        state.pass(60_000);
        state.landing_ms = 0;
    });
    assert_eq!(engine_show(&surface, 1, "new"), Ok(PostAnswer::Taken));
    windows.with(|state| state.pass(5_000));
    assert_eq!(titles(&windows), [at(1, "new")]);
}

#[test]
fn a_newer_show_waits_for_one_that_comes_early() {
    let (windows, surface) = windows();
    schedule(&surface, 1, "old").expect("scheduled");
    windows.with(|state| {
        state.early_ms = 100;
        state.pass(59_900);
        state.landing_ms = 900;
    });
    surface.remove_scheduled(&[id(1)]).expect("removed");
    windows.with(|state| state.landing_ms = 0);
    assert_eq!(show(&surface, 1, "new"), Ok(PostAnswer::Taken));
    windows.with(|state| state.pass(5_000));
    assert_eq!(titles(&windows), [at(1, "new")]);
}

#[test]
fn a_show_waits_for_nothing_else() {
    let (windows, surface) = windows();
    schedule(&surface, 1, "old").expect("scheduled");
    schedule(&surface, 2, "other").expect("scheduled");
    // An ordinary removal, well before the time, takes one more look.
    engine_show(&surface, 1, "new").expect("shown");
    let paused = |windows: &FakeWindows| windows.with(|state| state.paused_ms);
    assert_eq!(paused(&windows), LOOK_INTERVAL_MS);
    // Another id's comes due, and one that is there for long.
    windows.with(|state| state.pass(60_000));
    engine_show(&surface, 1, "newer").expect("shown");
    windows.with(|state| state.pass(2_000));
    engine_show(&surface, 2, "newer").expect("shown");
    assert_eq!(paused(&windows), LOOK_INTERVAL_MS);
}

#[test]
fn a_newer_schedule_waits_for_one_that_came_due() {
    let (windows, surface) = windows();
    schedule(&surface, 1, "old").expect("scheduled");
    windows.with(|state| {
        state.landing_ms = 900;
        state.pass(60_000);
    });
    schedule(&surface, 1, "new").expect("scheduled");
    assert_eq!(titles(&windows), [at(1, "old")], "it is there before");
}

#[test]
fn the_close_cuts_the_wait_for_an_older_one() {
    let (windows, surface) = windows();
    schedule(&surface, 1, "old").expect("scheduled");
    windows.with(|state| {
        state.landing_ms = 900;
        state.pass(60_000);
    });
    surface.remove_scheduled(&[id(1)]).expect("removed");
    surface.close();
    assert_eq!(show(&surface, 1, "new"), Err(SurfaceError::Failed));
    assert_eq!(windows.with(|state| state.paused_ms), 0);
}

#[test]
fn a_look_that_fails_proves_nothing() {
    let (windows, surface) = windows();
    windows.with(|state| state.refused = Some(Call::Shown));
    let removal = surface.remove_shown(&every_id());
    assert_eq!(removal, Err(SurfaceError::Failed));
    windows.with(|state| state.refused = Some(Call::Unschedule));
    let removal = surface.remove_scheduled(&every_id());
    assert_eq!(removal, Err(SurfaceError::Failed));
}

#[test]
fn after_the_close_nothing_posts_or_waits() {
    let (windows, surface) = windows();
    show(&surface, 1, "one").expect("shown");
    windows.with(|state| state.removal_ms = 300);
    surface.close();
    assert_eq!(show(&surface, 2, "two"), Err(SurfaceError::Failed));
    assert_eq!(schedule(&surface, 2, "two"), Err(SurfaceError::Failed));
    let _asked = surface.remove_shown(&every_id());
    let calls = windows.with(|state| state.calls.clone());
    assert!(calls.contains(&Call::RemoveEvery), "it is asked for");
    assert_eq!(windows.with(|state| state.paused_ms), 0);
    windows.with(|state| state.pass(300));
    assert_eq!(titles(&windows), []);
}

#[test]
fn a_forgotten_app_leaves_nothing() {
    let (windows, surface) = windows();
    show(&surface, 1, "one").expect("shown");
    schedule(&surface, 2, "two").expect("scheduled");
    let app = AppId::checked(fake::APP_ID).expect("an app id");
    // Windows lets the scheduled one go at the second time only.
    windows.with(|state| state.removals_ignored = 1);
    assert_eq!(forget_app(&windows, &app), Ok(()));
    assert_eq!(titles(&windows), []);
    assert_eq!(windows.with(|state| state.schedule.len()), 0);
    assert_eq!(windows.registry().all(), []);
}

#[test]
fn a_toast_that_stays_is_told_while_forgetting() {
    for (number, is_shown) in [(1, true), (2, false)] {
        let (windows, surface) = windows();
        if is_shown {
            show(&surface, number, "one").expect("shown");
        } else {
            schedule(&surface, number, "one").expect("scheduled");
        }
        windows.with(|state| state.removals_ignored = u32::MAX);
        let app = AppId::checked(fake::APP_ID).expect("an app id");
        assert_eq!(forget_app(&windows, &app), Err(NoToast));
        assert_eq!(windows.registry().all(), []);
    }
}

#[test]
fn a_refusal_while_forgetting_stops_nothing() {
    for refused in [Call::Unschedule, Call::RemoveEvery] {
        let (windows, surface) = windows();
        show(&surface, 1, "one").expect("shown");
        windows.with(|state| state.refused = Some(refused));
        let app = AppId::checked(fake::APP_ID).expect("an app id");
        assert_eq!(forget_app(&windows, &app), Err(NoToast));
        assert_eq!(windows.registry().all(), []);
        let is_there = refused == Call::RemoveEvery;
        assert_eq!(titles(&windows).len(), usize::from(is_there));
    }
}

/// With the keys there, a tap finds its way by a class that is served.
#[test]
fn a_tap_tells_its_place_unless_the_class_is_refused() {
    let (windows, surface) = windows();
    let tells = || surface.abilities().tells_place_of_tap;
    assert!(tells(), "the first post writes the keys");
    windows.with(|state| state.serves_refused = u32::MAX);
    assert_eq!(show(&surface, 1, "one"), Ok(PostAnswer::Taken));
    assert!(!tells(), "Windows refuses the class");
    windows.with(|state| state.serves_refused = 0);
    assert!(tells());
    let app = AppId::checked(fake::APP_ID).expect("an app id");
    forget_app(&windows, &app).expect("forgotten");
    assert!(tells(), "the next post writes them again");
    surface.close();
    assert!(!tells());
}
