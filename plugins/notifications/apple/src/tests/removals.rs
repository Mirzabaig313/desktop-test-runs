//! What is left after a remove and a clear: nothing of this plugin's, and everything of others'.

use std::sync::Arc;
use std::time::Duration;

use framebind_notice_center::testing::{
    Asked, CenterState, FakeCenter, FakeNotice, MAX_KEPT_SCHEDULED,
};
use framebind_notice_center::{Notice, ShowAnswer};
use framebind_plugin_notifications::platform::{REMOVE, SHOW};

use super::{App, Content, DONE, EVERY_ID, OFF, TAKEN, is_failure, one, other_plugin};

#[test]
fn clear_removes_pending_and_delivered() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    for id in [0, 7, 23] {
        let _show = app.show(&Content::new(id, "shown"));
        assert_eq!(app.schedule(&Content::new(id, "later")).as_deref(), TAKEN);
    }
    assert_eq!((app.on_screen().len(), app.scheduled().len()), (3, 3));
    assert_eq!(app.clear(), DONE);
    assert_eq!((app.on_screen().len(), app.scheduled().len()), (0, 0));
    let every_id: Vec<usize> = EVERY_ID.collect();
    center.read(|state| {
        assert_eq!(state.removed_scheduled.last(), Some(&every_id));
        assert_eq!(state.removed_shown, [every_id]);
        assert!(state.removed.is_empty());
    });
}

/// What an app that starts locked relies on.
#[test]
fn a_clear_reaches_an_earlier_run() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let _show = app.show(&Content::new(3, "shown"));
    assert_eq!(app.schedule(&Content::new(4, "later")).as_deref(), TAKEN);
    let app = app.restart();
    assert_eq!((app.on_screen().len(), app.scheduled().len()), (1, 1));
    assert_eq!(app.clear(), DONE);
    assert_eq!((app.on_screen().len(), app.scheduled().len()), (0, 0));
}

#[test]
fn a_remove_takes_its_own_id_only() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    for id in [1, 2] {
        let _show = app.show(&Content::new(id, "shown"));
        assert_eq!(app.schedule(&Content::new(id, "later")).as_deref(), TAKEN);
    }
    assert_eq!(app.answer(REMOVE, one(1)), DONE);
    app.settle();
    let left = center.read(|state| {
        let names = state.list.iter().chain(&state.scheduled);
        names
            .map(|notice| notice.identifier().to_owned())
            .collect::<Vec<_>>()
    });
    assert_eq!(left, ["dev.framebind.notifications.2"; 2]);
}

#[test]
fn two_plugins_leave_each_other_alone() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let live = other_plugin(&center);
    let own = FakeNotice::named("the app's own");
    center.read(|state| state.list.push(own));
    let shown = live.show(0, true, &Notice::new("live"), || {});
    assert_eq!(shown, Ok(ShowAnswer::Shown));
    let _show = app.show(&Content::new(0, "notice"));
    assert_eq!(app.schedule(&Content::new(1, "later")).as_deref(), TAKEN);
    assert_eq!(app.clear(), DONE);
    app.settle();
    assert_eq!(app.on_screen(), ["", "live"], "the app's own has no title");
    let _show = app.show(&Content::new(0, "notice"));
    assert!(live.begin_removal(&[0, 1, 2, 3]).finish().is_ok());
    assert_eq!(app.on_screen(), ["", "notice"]);
}

/// An app with a scheduled one, whose time comes while the system takes 900 ms to bring it on
/// screen. It is in neither list then.
fn app_with_one_in_neither_list(is_of_this_run: bool) -> App {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    assert_eq!(app.schedule(&Content::new(5, "secret")).as_deref(), TAKEN);
    let app = if is_of_this_run { app } else { app.restart() };
    center.read(|state| state.delivery_ms = 900);
    center.come_due(0);
    assert!(app.on_screen().is_empty() && app.scheduled().is_empty());
    app
}

#[test]
fn one_that_comes_due_during_a_clear_goes() {
    for is_of_this_run in [true, false] {
        let app = app_with_one_in_neither_list(is_of_this_run);
        assert_eq!(app.clear(), DONE, "no list has it");
        app.pass(900);
        assert_eq!(app.on_screen(), ["secret"], "it is on screen for a moment");
        app.pass(100);
        app.settle();
        assert!(app.on_screen().is_empty(), "{is_of_this_run}");
        let removals = app.center.read(|state| state.removed_shown.len());
        assert_eq!(removals, 2);
    }
}

/// In front it never gets on screen: the delegate knows of the clear.
#[test]
fn one_that_comes_due_in_front_never_shows() {
    for is_of_this_run in [true, false] {
        let app = app_with_one_in_neither_list(is_of_this_run);
        app.center.read(|state| state.is_in_front = true);
        assert_eq!(app.clear(), DONE);
        app.pass(900);
        assert!(app.on_screen().is_empty(), "{is_of_this_run}");
    }
}

/// Between the two removals of a clear it leaves the first list, and is on screen for the second.
#[test]
fn one_that_comes_due_between_two_removals_goes() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    assert_eq!(app.schedule(&Content::new(5, "secret")).as_deref(), TAKEN);
    center.read(|state| {
        state.removals_ignored = usize::MAX;
        state.holds = Some(Asked::ListScheduled);
    });
    let clear = app.call(super::CLEAR, Vec::new());
    center.wait_until(|state| !state.removed_scheduled.is_empty());
    center.come_due(0);
    center.read(|state| state.removals_ignored = 0);
    center.release();
    assert_eq!(clear.answer(), DONE);
    assert!(app.on_screen().is_empty() && app.scheduled().is_empty());
}

#[test]
fn a_clear_that_finds_nothing_ends_at_once() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    assert_eq!(app.clear(), DONE);
    app.settle();
    let shown_removals = || center.read(|state| state.removed_shown.len());
    assert_eq!(shown_removals(), 2, "an earlier run can have left one");
    assert_eq!(app.clear(), DONE);
    app.settle();
    assert_eq!(shown_removals(), 3, "nothing can be on its way now");
}

#[test]
fn a_clear_that_fails_is_made_again() {
    let center = Arc::new(FakeCenter::new());
    let app = App::within(&center, Duration::from_millis(1));
    let _show = app.show(&Content::new(1, "shown"));
    assert_eq!(app.schedule(&Content::new(2, "later")).as_deref(), TAKEN);
    center.read(|state| state.removals_ignored = usize::MAX);
    assert!(is_failure(&app.clear()));
    assert_eq!((app.on_screen().len(), app.scheduled().len()), (1, 1));
    center.read(|state| state.removals_ignored = 0);
    app.pass(1_000);
    app.settle();
    assert_eq!((app.on_screen().len(), app.scheduled().len()), (0, 0));
}

/// The app's show failed, and the system takes it after the clear.
#[test]
fn a_late_post_after_a_clear_is_removed() {
    for is_scheduled in [false, true] {
        let center = Arc::new(FakeCenter::with(|state| {
            state.holds = Some(Asked::Post);
            state.takes_posts_late = true;
        }));
        let app = App::within(&center, Duration::from_millis(1));
        let content = Content::new(1, "late");
        let post = if is_scheduled {
            app.schedule(&content)
        } else {
            app.answer(SHOW, content.show())
        };
        assert!(is_failure(&post));
        assert_eq!(app.clear(), DONE);
        app.settle();
        let removals =
            |state: &mut CenterState| state.removed_shown.len() + state.removed_scheduled.len();
        let before = center.read(removals);
        center.release();
        app.settle();
        app.pass(1_000);
        assert_eq!(app.on_screen().len() + app.scheduled().len(), 0);
        // The center's own two, and those of the engine, which was told.
        assert!(center.read(removals) > before + 2);
    }
}

/// The center refuses it, and the notification that the clear took is not on screen yet.
#[test]
fn a_refused_show_leaves_the_second_removal() {
    let center = Arc::new(FakeCenter::with(|state| state.delivery_ms = 900));
    let app = App::on(&center);
    let _show = app.show(&Content::new(1, "secret"));
    assert_eq!(app.clear(), DONE);
    center.read(|state| state.status = 1);
    let refused = app.show_later(&Content::new(1, "next"));
    assert_eq!(refused.as_deref(), OFF);
    app.settle();
    assert!(app.on_screen().is_empty());
}

/// The second removal of what a show took the place of names the id that shows something now.
#[test]
fn a_second_removal_leaves_the_newer_show() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.delivery_ms = 900;
        state.is_in_front = true;
    }));
    let app = App::on(&center);
    assert_eq!(app.schedule(&Content::new(1, "later")).as_deref(), TAKEN);
    let show = app.show_later(&Content::new(1, "now"));
    app.settle();
    assert_eq!(show.as_deref(), TAKEN);
    assert_eq!(app.on_screen(), ["now"]);
}

#[test]
fn a_silent_list_still_gets_the_removal() {
    for held in [Asked::List, Asked::ListScheduled] {
        let center = Arc::new(FakeCenter::new());
        let app = App::within(&center, Duration::from_millis(1));
        let _show = app.show(&Content::new(1, "shown"));
        assert_eq!(app.schedule(&Content::new(1, "later")).as_deref(), TAKEN);
        center.read(|state| state.holds = Some(held));
        assert!(is_failure(&app.clear()));
        assert_eq!((app.on_screen().len(), app.scheduled().len()), (0, 0));
        center.release();
    }
}

/// The system brings a scheduled one on screen after the show that the app made behind its clear.
#[test]
fn a_cleared_one_never_covers_a_newer_show() {
    for is_of_this_run in [true, false] {
        let app = app_with_one_in_neither_list(is_of_this_run);
        app.center.read(|state| state.lands_in_any_order = true);
        assert_eq!(app.clear(), DONE);
        app.center.read(|state| state.delivery_ms = 0);
        let show = app.show_later(&Content::new(5, "locked"));
        assert_eq!(show.as_deref(), TAKEN);
        app.pass(2_000);
        app.settle();
        assert_eq!(app.on_screen(), ["locked"], "{is_of_this_run}");
    }
}

/// An app that locks as it leaves the screen of an iPhone, which suspends it unless it has a task.
#[test]
fn a_clear_keeps_the_app_awake_for_both() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.gives_background_time = true;
        state.delivery_ms = 900;
        state.removal_ms = 700;
    }));
    let app = App::on(&center);
    let _show = app.show(&Content::new(1, "secret"));
    let held = || center.read(|state| (state.tasks_begun, state.tasks_held));
    assert_eq!(app.clear(), DONE);
    assert_eq!(held(), (1, 1));
    app.pass(900);
    assert_eq!(app.on_screen(), ["secret"]);
    app.pass(100);
    app.settle();
    assert_eq!(held().1, 1, "until the calls are over for a while");
    assert!(app.on_screen().is_empty());
    app.pass(1_250);
    assert_eq!(held(), (1, 0), "one for all of it");
}

/// It is on screen and in no list. A removal reaches it by its name.
#[test]
fn one_that_is_not_listed_goes_too() {
    let center = Arc::new(FakeCenter::with(|state| state.listing_ms = 2_000));
    let app = App::on(&center);
    let _show = app.show(&Content::new(1, "secret"));
    assert_eq!(app.clear(), DONE);
    app.settle();
    app.pass(2_000);
    assert!(app.on_screen().is_empty());
}

/// The system keeps 64 for an app, forgets the oldest and tells nobody, so a schedule of the app's
/// own can take the place of one of these.
#[test]
fn the_oldest_of_65_is_forgotten_in_silence() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let own = |number: usize| FakeNotice::named(&format!("the app's {number}"));
    center.read(|state| state.scheduled.extend((0..MAX_KEPT_SCHEDULED).map(own)));
    let content = Content::new(1, "reminder");
    assert_eq!(app.schedule(&content).as_deref(), TAKEN);
    center.read(|state| {
        assert_eq!(state.scheduled.len(), MAX_KEPT_SCHEDULED);
        assert_ne!(state.scheduled[0], own(0));
        assert_eq!(state.scheduled[63].title(), "reminder");
    });
    assert_eq!(app.clear(), DONE);
    assert_eq!(app.scheduled().len(), MAX_KEPT_SCHEDULED - 1);
}
