//! A show of an id whose scheduled one comes due at that moment: the newer text is the one that
//! stays, and a show with none near its time waits for nothing.

use std::sync::Arc;
use std::time::Duration;

use framebind_notice_center::testing::{Asked, FakeCenter};

use super::{App, Content, TAKEN, is_failure};

/// How long after its time the scheduled one is on screen.
const ON_ITS_WAY_MS: u32 = 400;

/// An app whose scheduled one, id 5, just came due. It is in neither list, and can land on top of a
/// newer one.
fn app_with_one_on_its_way(delivery_ms: u32) -> App {
    let center = Arc::new(FakeCenter::with(|state| {
        state.lands_in_any_order = true;
        state.passes_time_in_pauses = true;
        state.delivery_ms = delivery_ms;
    }));
    let app = App::on(&center);
    let old = Content::new(5, "old").schedule(2_000);
    assert_eq!(app.answer(super::SCHEDULE, old).as_deref(), TAKEN);
    app.pass(2_000);
    assert!(app.on_screen().is_empty() && app.scheduled().is_empty());
    app
}

fn looks(app: &App) -> usize {
    let is_look = |asked: &&Asked| **asked == Asked::List;
    app.center
        .read(|state| state.asked.iter().filter(is_look).count())
}

/// The post waits until the old one is there, and takes its place.
#[test]
fn one_that_lands_before_the_post_is_replaced() {
    let app = app_with_one_on_its_way(ON_ITS_WAY_MS);
    app.center.read(|state| state.delivery_ms = 0);
    let _show = app.show(&Content::new(5, "new"));
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
    assert_eq!(app.center.read(|state| state.posted.len()), 2);
}

/// The old one takes longer than a show waits for it, and lands while the post is not answered.
#[test]
fn one_that_lands_during_the_post_is_replaced() {
    let app = app_with_one_on_its_way(1_100);
    app.center.read(|state| {
        state.delivery_ms = 0;
        state.holds = Some(Asked::Post);
    });
    let show = app.call(super::SHOW, Content::new(5, "new").show());
    app.center.wait_until(|state| state.posted.len() == 2);
    app.pass(200);
    assert_eq!(app.on_screen(), ["old"]);
    app.center.release();
    app.driver.wait_for_calls();
    drop(show);
    assert_eq!(app.on_screen(), ["new"]);
}

/// The same, once the post is answered: the show looks until its own text is there.
#[test]
fn one_that_lands_after_the_post_is_replaced() {
    let app = app_with_one_on_its_way(1_100);
    app.center.read(|state| state.delivery_ms = 200);
    let _show = app.show(&Content::new(5, "new"));
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
    assert_eq!(app.center.read(|state| state.posted.len()), 3, "once more");
}

/// An earlier run scheduled it, and it says itself when it is due.
#[test]
fn one_of_an_earlier_run_is_replaced_too() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.lands_in_any_order = true;
        state.passes_time_in_pauses = true;
    }));
    let app = App::on(&center);
    for (id, after_ms) in [(6, 9_900), (5, 10_100)] {
        let old = Content::new(id, "old").schedule(after_ms);
        assert_eq!(app.answer(super::SCHEDULE, old).as_deref(), TAKEN);
    }
    let app = app.restart();
    // Time passes in steps of 250 ms, so this ends 100 ms before the other is due.
    while app.scheduled().len() == 2 {
        app.pass(250);
    }
    assert_eq!(app.scheduled(), ["old"]);
    // It is listed as waiting, and its time comes before the removal is carried out.
    center.read(|state| {
        state.delivery_ms = ON_ITS_WAY_MS;
        state.removal_ms = 600;
        state.holds = Some(Asked::Post);
        state.takes_posts_late = true;
    });
    let _show = app.call(super::SHOW, Content::new(5, "new").show());
    center.wait_until(|state| state.posted.len() == 3);
    // The new one is quicker than the old one.
    center.read(|state| state.delivery_ms = 0);
    center.release();
    app.driver.wait_for_calls();
    app.pass(2_000);
    let titles = app.on_screen();
    assert_eq!(titles, ["old", "new"], "the first is id 6");
}

/// In front the delegate refuses the old one, which was removed, so the show waits no longer.
#[test]
fn one_that_the_delegate_refused_is_not_waited_for() {
    let app = app_with_one_on_its_way(100);
    app.center.read(|state| state.is_in_front = true);
    let _show = app.show(&Content::new(5, "new"));
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
    // One look each 20 ms until the refusal, and those for the new one.
    assert!(looks(&app) < 20, "{}", looks(&app));
}

#[test]
fn a_show_with_none_near_its_time_looks_for_nothing() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.lands_in_any_order = true;
        state.passes_time_in_pauses = true;
        state.delivery_ms = ON_ITS_WAY_MS;
    }));
    let app = App::on(&center);
    let _show = app.show(&Content::new(5, "with nothing scheduled"));
    let _show = app.show(&Content::new(6, "with nothing scheduled"));
    assert_eq!(
        app.schedule(&Content::new(6, "in a minute")).as_deref(),
        TAKEN
    );
    app.pass(2_000);
    let _show = app.show(&Content::new(6, "new"));
    // One that came long ago is replaced like any other.
    let old = Content::new(7, "old").schedule(2_000);
    assert_eq!(app.answer(super::SCHEDULE, old).as_deref(), TAKEN);
    app.pass(4_000);
    let _show = app.show(&Content::new(7, "new"));
    assert_eq!(looks(&app), 0);
}

/// An app like the other one, whose calls wait 40 ms, and whose old one never gets on screen.
fn app_that_waits_40_ms() -> App {
    let center = Arc::new(FakeCenter::with(|state| {
        state.lands_in_any_order = true;
        state.delivery_ms = 5_000;
    }));
    let app = App::within(&center, Duration::from_millis(40));
    let old = Content::new(5, "old").schedule(2_000);
    assert_eq!(app.answer(super::SCHEDULE, old).as_deref(), TAKEN);
    app.pass(2_000);
    app
}

/// The engine tells the app after 5 seconds that a show failed, so all its questions share one
/// bound, a quarter longer than another call's.
#[test]
fn a_show_that_waits_has_one_bound() {
    let app = app_that_waits_40_ms();
    let answer_ms = Duration::from_millis(15);
    app.center
        .read(|state| state.answers_after = Some(answer_ms));
    let show = app.answer(super::SHOW, Content::new(5, "new").show());
    assert!(is_failure(&show), "{show:?}");
    assert!(looks(&app) <= 5, "{} looks in 50 ms", looks(&app));
    assert_eq!(
        app.center.read(|state| state.posted.len()),
        1,
        "the old one"
    );
}

/// The app schedules the id again as the older one comes due, and shows it within the second.
#[test]
fn one_that_a_schedule_replaced_does_not_stay() {
    let app = app_with_one_on_its_way(ON_ITS_WAY_MS);
    let next = Content::new(5, "next").schedule(60_000);
    assert_eq!(app.answer(super::SCHEDULE, next).as_deref(), TAKEN);
    app.center.read(|state| state.delivery_ms = 0);
    let _show = app.show(&Content::new(5, "new"));
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
    assert!(app.scheduled().is_empty());
}

/// One that came in time was replaced by the show, which posts and sounds once.
#[test]
fn a_show_that_waited_posts_once() {
    let app = app_with_one_on_its_way(ON_ITS_WAY_MS);
    // The new one takes a while to be listed, and the old one is there until then.
    app.center.read(|state| state.delivery_ms = 300);
    let _show = app.show(&Content::new(5, "new"));
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
    assert_eq!(app.center.read(|state| state.posted.len()), 2);
}

/// A second post, for one that came late, raises no second banner.
#[test]
fn the_second_post_is_quiet() {
    let app = app_with_one_on_its_way(1_100);
    app.center.read(|state| state.delivery_ms = 200);
    let _show = app.show(&Content::new(5, "new"));
    app.pass(2_000);
    let banners = app.center.read(|state| {
        let shown = state.details.iter().skip(1);
        shown.map(|post| post.raises_banner).collect::<Vec<_>>()
    });
    assert_eq!(banners, [true, false]);
}

/// The user set the clock an hour ahead since an earlier run scheduled it.
#[test]
fn a_clock_that_was_set_changes_nothing() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.lands_in_any_order = true;
        state.passes_time_in_pauses = true;
    }));
    let app = App::on(&center);
    let old = Content::new(5, "old").schedule(60_000);
    assert_eq!(app.answer(super::SCHEDULE, old).as_deref(), TAKEN);
    let app = app.restart();
    app.pass(5_000);
    center.set_clock_ahead(0, 4_000);
    // It comes due after it was listed, and before the removal is carried out.
    center.read(|state| {
        state.removals_ignored = 1;
        state.holds = Some(Asked::ListScheduled);
    });
    let show = app.call(super::SHOW, Content::new(5, "new").show());
    center.wait_until(|state| !state.removed_scheduled.is_empty());
    center.read(|state| state.delivery_ms = ON_ITS_WAY_MS);
    center.come_due(0);
    center.read(|state| state.delivery_ms = 0);
    center.release();
    app.driver.wait_for_calls();
    drop(show);
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
}

/// The clock that the half counts with stood still for most of the hour.
#[test]
fn one_that_came_closer_in_the_phones_sleep_is_replaced() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.lands_in_any_order = true;
        state.passes_time_in_pauses = true;
    }));
    let app = App::on(&center);
    let old = Content::new(5, "old").schedule(3_600_000);
    assert_eq!(app.answer(super::SCHEDULE, old).as_deref(), TAKEN);
    center.sleep(3_599_900);
    // It is listed as waiting, and its time comes before the removal is carried out.
    center.read(|state| {
        state.delivery_ms = ON_ITS_WAY_MS;
        state.removal_ms = 600;
        state.holds = Some(Asked::Post);
        state.takes_posts_late = true;
    });
    let _show = app.call(super::SHOW, Content::new(5, "new").show());
    center.wait_until(|state| state.posted.len() == 2);
    center.read(|state| state.delivery_ms = 0);
    center.release();
    app.driver.wait_for_calls();
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
}

/// The same for one that a schedule replaces as it comes due.
#[test]
fn one_that_a_schedule_replaced_after_a_sleep_does_not_stay() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.lands_in_any_order = true;
        state.passes_time_in_pauses = true;
        state.delivery_ms = ON_ITS_WAY_MS;
    }));
    let app = App::on(&center);
    let old = Content::new(5, "old").schedule(3_600_000);
    assert_eq!(app.answer(super::SCHEDULE, old).as_deref(), TAKEN);
    center.sleep(3_600_000);
    app.pass(25);
    assert!(app.on_screen().is_empty() && app.scheduled().is_empty());
    let next = Content::new(5, "next").schedule(60_000);
    assert_eq!(app.answer(super::SCHEDULE, next).as_deref(), TAKEN);
    center.read(|state| state.delivery_ms = 0);
    let _show = app.show(&Content::new(5, "new"));
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
}

/// The user set the clock back, so by that the old one is not due yet.
#[test]
fn one_that_is_due_by_the_other_clock_alone_does_not_stay() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.lands_in_any_order = true;
        state.passes_time_in_pauses = true;
        state.delivery_ms = ON_ITS_WAY_MS;
    }));
    let app = App::on(&center);
    let old = Content::new(5, "old").schedule(2_000);
    assert_eq!(app.answer(super::SCHEDULE, old).as_deref(), TAKEN);
    center.set_clock_back(3_600_000);
    app.pass(2_000);
    let next = Content::new(5, "next").schedule(60_000);
    assert_eq!(app.answer(super::SCHEDULE, next).as_deref(), TAKEN);
    center.read(|state| state.delivery_ms = 0);
    let _show = app.show(&Content::new(5, "new"));
    app.pass(2_000);
    assert_eq!(app.on_screen(), ["new"]);
}
