//! What the close does, and what it leaves.

use std::sync::Arc;

use framebind_core::plugin::PluginError;
use framebind_notice_center::testing::{Asked, FakeCenter};
use framebind_plugin_notifications::platform::{CLEAR, SCHEDULE, SHOW};

use super::{App, Content, DONE, TAKEN, is_failure};

fn close(app: &App) {
    app.driver.close();
    app.driver.wait_for_hooks();
}

/// A notification is meant to outlive its app.
#[test]
fn a_close_removes_nothing_by_itself() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    let _show = app.show(&Content::new(1, "shown"));
    assert_eq!(app.schedule(&Content::new(2, "later")).as_deref(), TAKEN);
    app.settle();
    close(&app);
    assert_eq!((app.on_screen().len(), app.scheduled().len()), (1, 1));
    assert!(center.read(|state| state.removed_shown.is_empty()));
}

/// The clear waits behind a show that the system holds up, and never gets a thread.
#[test]
fn a_clear_in_the_queue_is_made() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    assert_eq!(app.schedule(&Content::new(2, "later")).as_deref(), TAKEN);
    let _show = app.show(&Content::new(1, "shown"));
    center.read(|state| state.holds = Some(Asked::Status));
    let waiting = app.call(SHOW, Content::new(3, "never").show());
    center.wait_until(|state| state.holds.is_some() && state.asked.ends_with(&[Asked::Status]));
    let clear = app.call(CLEAR, Vec::new());
    app.driver.close();
    assert_eq!(clear.answer(), Err(PluginError::HostGone));
    assert_eq!(waiting.answer(), Err(PluginError::HostGone));
    center.wait_until(|state| state.list.is_empty() && state.scheduled.is_empty());
    center.release();
    app.driver.wait_for_calls();
    app.settle();
    assert!(
        app.on_screen().is_empty(),
        "the one that waited is not posted"
    );
}

/// The second removal is made at the close, where one can still be on its way.
#[test]
fn a_close_right_after_a_clear_asks_again() {
    let center = Arc::new(FakeCenter::with(|state| state.delivery_ms = 900));
    let app = App::on(&center);
    let _show = app.show(&Content::new(1, "secret"));
    assert_eq!(app.clear(), DONE);
    center.deliver_all();
    assert_eq!(app.on_screen(), ["secret"]);
    app.driver.close();
    center.wait_until(|state| state.list.is_empty());
    app.driver.wait_for_hooks();
}

/// At a quit the main thread, which a post waits for, is the one that closes the half.
#[test]
fn a_post_that_waits_past_the_close_is_none() {
    for method in [SHOW, SCHEDULE] {
        for held in [Asked::Status, Asked::Delegate] {
            let center = Arc::new(FakeCenter::new());
            let app = App::on(&center);
            let asked = center.read(|state| {
                state.holds = Some(held);
                state.asked.len()
            });
            let content = Content::new(1, "never");
            let payload = if method == SHOW {
                content.show()
            } else {
                content.schedule(1)
            };
            let _post = app.call(method, payload);
            center.wait_until(|state| state.asked[asked..].contains(&held));
            close(&app);
            center.release();
            app.driver.wait_for_calls();
            app.settle();
            assert!(center.read(|state| state.posted.is_empty()), "{held:?}");
        }
    }
}

#[test]
fn a_closed_half_posts_nothing() {
    let center = Arc::new(FakeCenter::new());
    let app = App::on(&center);
    close(&app);
    let show = app.answer(SHOW, Content::new(1, "T").show());
    assert!(!is_failure(&show));
    assert_eq!(show, Err(PluginError::HostGone));
    assert!(center.read(|state| state.posted.is_empty()));
}
