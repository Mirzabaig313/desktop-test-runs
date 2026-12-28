//! What a show and a schedule post, and what they take the place of.

use std::sync::Arc;
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_notice_center::Presentation;
use framebind_notice_center::testing::{Asked, FakeCenter, PostAnswer, PostedDetails};
use framebind_plugin_notifications::platform::{SCHEDULE, SHOW};

use super::{
    App, Content, HIDDEN, NORMAL, OFF, SHOWN, SILENT, TAKEN, UNLESS_HIDDEN, URGENT, is_failure,
};

fn details(center: &FakeCenter) -> PostedDetails {
    center.read(|state| state.details.last().cloned().expect("a post"))
}

/// Apple has no way to keep one off the lock screen, so the text of a hidden one never leaves.
#[test]
fn a_hidden_one_posts_its_title_only() {
    for (lock_screen, text) in [
        (HIDDEN, None),
        (UNLESS_HIDDEN, Some("Secret text")),
        (SHOWN, Some("Secret text")),
    ] {
        let center = Arc::new(FakeCenter::new());
        let app = App::on(&center);
        let content = Content {
            text: Some("Secret text"),
            lock_screen,
            ..Content::new(3, "Title")
        };
        let _show = app.show(&content);
        assert_eq!(app.schedule(&content).as_deref(), TAKEN);
        center.read(|state| {
            assert_eq!(state.posted.len(), 2, "a show and a schedule");
            for posted in &state.posted {
                assert_eq!((posted.slot, posted.title.as_str()), (3, "Title"));
                assert_eq!(posted.body.as_deref(), text, "{lock_screen:?}");
            }
        });
    }
}

#[test]
fn an_importance_is_a_banner_with_sound_or_neither() {
    for (importance, is_loud) in [(SILENT, false), (NORMAL, true), (URGENT, true)] {
        let center = Arc::new(FakeCenter::new());
        let app = App::on(&center);
        let content = Content {
            importance,
            channel: "sync",
            place: 7,
            ..Content::new(0, "T")
        };
        let _show = app.show(&content);
        let posted = details(&center);
        assert_eq!(
            (posted.raises_banner, posted.has_sound),
            (is_loud, is_loud),
            "{importance}"
        );
        assert_eq!(posted.thread.as_deref(), Some("sync"));
        assert_eq!((posted.place, posted.after_ms), (Some(7), None));
        assert_eq!(app.schedule(&content).as_deref(), TAKEN);
        let scheduled = details(&center);
        assert_eq!(scheduled.after_ms, Some(60_000));
        assert_eq!(scheduled.raises_banner, is_loud);
    }
}

#[test]
fn a_show_takes_the_place_of_both() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let _first = app.show(&Content::new(1, "first"));
    assert_eq!(app.schedule(&Content::new(1, "later")).as_deref(), TAKEN);
    assert_eq!(app.schedule(&Content::new(2, "other")).as_deref(), TAKEN);
    let _second = app.show(&Content::new(1, "second"));
    assert_eq!(app.on_screen(), ["second"]);
    assert_eq!(app.scheduled(), ["other"], "that of another id stays");
}

#[test]
fn a_schedule_replaces_the_pending_one() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let _show = app.show(&Content::new(1, "on screen"));
    assert_eq!(app.schedule(&Content::new(1, "old")).as_deref(), TAKEN);
    assert_eq!(app.schedule(&Content::new(1, "new")).as_deref(), TAKEN);
    assert_eq!(app.scheduled(), ["new"]);
    assert_eq!(app.on_screen(), ["on screen"], "it stays until then");
    center.come_due(0);
    assert_eq!(app.on_screen(), ["new"]);
}

/// The delegate of a run of the app is asked about what the run before it scheduled.
#[test]
fn a_reminder_shows_in_front_after_a_restart() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    assert_eq!(app.schedule(&Content::new(1, "reminder")).as_deref(), TAKEN);
    let app = app.restart();
    center.read(|state| state.is_in_front = true);
    center.come_due(0);
    assert_eq!(app.on_screen(), ["reminder"]);
}

#[test]
fn a_silent_one_is_listed_only_in_front() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    for (importance, expected) in [
        (SILENT, Presentation::List),
        (NORMAL, Presentation::ListAndBanner),
    ] {
        let _show = app.show(&Content {
            importance,
            ..Content::new(1, "T")
        });
        let arriving = center.read(|state| state.list[0].clone());
        assert_eq!(center.arrive(&arriving), expected, "{importance}");
    }
}

#[test]
fn a_user_who_said_no_gets_nothing() {
    // Not asked, and refused.
    for status in [0, 1] {
        let center = Arc::new(FakeCenter::with(|state| state.status = status));
        let app = App::on(&center);
        for method in [SHOW, SCHEDULE] {
            let content = Content::new(1, "T");
            let payload = if method == SHOW {
                content.show()
            } else {
                content.schedule(1)
            };
            assert_eq!(app.answer(method, payload).as_deref(), OFF);
        }
        assert!(center.read(|state| state.posted.is_empty()), "{status}");
    }
    let center = Arc::new(FakeCenter::with(|state| {
        state.post_answer = PostAnswer::NotAllowed;
    }));
    assert_eq!(
        App::on(&center).schedule(&Content::new(1, "T")).as_deref(),
        OFF
    );
}

#[test]
fn a_refused_or_silent_post_fails() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.post_answer = PostAnswer::Failed;
    }));
    let app = App::on(&center);
    let failed = app.answer(SHOW, Content::new(1, "T").show());
    assert!(is_failure(&failed));
    assert!(is_failure(&app.schedule(&Content::new(1, "T"))));
    for held in [Asked::Status, Asked::ListScheduled, Asked::Post] {
        let center = Arc::new(FakeCenter::with(|state| state.holds = Some(held)));
        let app = App::within(&center, Duration::from_millis(1));
        let failed = app.answer(SHOW, Content::new(1, "T").show());
        assert!(is_failure(&failed), "{held:?}");
        center.release();
    }
}

#[test]
fn a_bad_request_reaches_no_center() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let asked = center.read(|state| state.asked.len());
    for payload in [
        Content::new(24, "T").show(),
        Content::new(1, "").show(),
        Vec::new(),
    ] {
        assert_eq!(app.answer(SHOW, payload), Err(PluginError::BadMessage));
    }
    for after_ms in [0, 2_592_000_001] {
        let payload = Content::new(1, "T").schedule(after_ms);
        assert_eq!(app.answer(SCHEDULE, payload), Err(PluginError::BadMessage));
    }
    assert_eq!(center.read(|state| state.asked.len()), asked);
}
