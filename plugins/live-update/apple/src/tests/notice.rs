//! The notification: what is posted, what each answer of the system's becomes, and what is left
//! after an end.

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Duration;

use framebind_core::plugin::PluginError;
use framebind_plugin_live_update::platform::{
    ACCESS, OPEN_PROMOTION_SETTINGS, REQUEST_NOTIFICATIONS, SHOW,
};

use super::fake::{Asked, FakeCenter, Posted};
use super::{
    HIDDEN, LONG, SHOWN, UNLESS_HIDDEN, answer, driver, driver_within, end_all, full, post,
    show_reply,
};
use crate::notifier::PostAnswer;

/// An access reply of a Mac: whether it may post, unsupported, level 0.
fn mac_access(notifications: bool) -> Result<Vec<u8>, PluginError> {
    Ok(vec![u8::from(notifications), 2, 0, 0, 0, 0])
}

fn is_failure(answer: &Result<Vec<u8>, PluginError>) -> bool {
    matches!(answer, Err(PluginError::Plugin { .. }))
}

#[test]
fn each_status_reads_as_allowed_or_not() {
    let expected = [
        (-1, false),
        (0, false),
        (1, false),
        (2, true),
        (3, true),
        (4, true),
        (5, false),
    ];
    for (status, allowed) in expected {
        let center = Arc::new(FakeCenter::with(|state| state.status = status));
        let access = answer(&driver(&center, None), ACCESS, Vec::new());
        assert_eq!(access, mac_access(allowed), "status {status}");
    }
}

#[test]
fn a_hidden_one_posts_its_title_only() {
    let center = Arc::new(FakeCenter::new());
    let reply = show_reply(&driver(&center, None), full(1, HIDDEN));
    assert_eq!(reply, [0, 3], "shown, and nothing to promote it to");
    let posted = center.read(|state| state.posted.clone());
    let title_only = Posted {
        slot: posted[0].slot,
        is_first: true,
        title: "T".to_owned(),
        body: None,
    };
    assert_eq!(posted, [title_only]);
}

#[test]
fn a_shown_one_posts_title_and_text() {
    for lock_screen in [SHOWN, UNLESS_HIDDEN] {
        let center = Arc::new(FakeCenter::new());
        show_reply(&driver(&center, None), full(1, lock_screen));
        let posted = center.read(|state| state.posted.remove(0));
        assert_eq!(
            (posted.title.as_str(), posted.body.as_deref()),
            ("T", Some("B"))
        );
    }
}

#[test]
fn an_app_that_may_not_post_posts_nothing() {
    let center = Arc::new(FakeCenter::with(|state| state.status = 1));
    assert_eq!(show_reply(&driver(&center, None), full(1, SHOWN)), [1, 3]);
    assert!(center.read(|state| state.posted.is_empty()));
}

#[test]
fn a_refused_post_says_why() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.post_answer = PostAnswer::NotAllowed;
    }));
    assert_eq!(show_reply(&driver(&center, None), full(1, SHOWN)), [1, 3]);
    let center = Arc::new(FakeCenter::with(|state| {
        state.post_answer = PostAnswer::Failed;
    }));
    let show = answer(&driver(&center, None), SHOW, full(1, SHOWN));
    assert!(is_failure(&show));
}

#[test]
fn a_silent_system_fails_the_call() {
    let center = Arc::new(FakeCenter::with(|state| state.holds = Some(Asked::Status)));
    let driver = driver_within(&center, None, Duration::ZERO);
    assert!(is_failure(&driver.call(ACCESS, Vec::new()).answer()));
    assert!(is_failure(&driver.call(SHOW, full(1, SHOWN)).answer()));
    assert!(center.read(|state| state.posted.is_empty()));
    // Answers after the wait reach nobody.
    center.release();
    assert!(center.read(|state| state.posted.is_empty()));
}

#[test]
fn a_late_post_is_removed() {
    let center = Arc::new(FakeCenter::with(|state| state.holds = Some(Asked::Post)));
    let driver = driver_within(&center, None, Duration::ZERO);
    assert!(is_failure(&driver.call(SHOW, full(1, SHOWN)).answer()));
    // The failed show's own end found the notification, so no second one is due.
    let removals = center.read(|state| state.removed.len());
    // The system took it after all.
    center.release();
    center.wait_until(|state| state.removed.len() > removals);
}

#[test]
fn a_late_refusal_removes_nothing() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Post);
        state.post_answer = PostAnswer::Failed;
    }));
    let driver = driver_within(&center, None, Duration::ZERO);
    assert!(is_failure(&driver.call(SHOW, full(1, SHOWN)).answer()));
    let ended = center.read(|state| state.removed.clone());
    assert_eq!(ended.len(), 2, "the sweep, and the failed show's own end");
    center.release();
    assert_eq!(driver.call(ACCESS, Vec::new()).answer(), mac_access(true));
    assert_eq!(center.read(|state| state.removed.clone()), ended);
}

#[test]
fn the_first_show_sets_the_delegate_first() {
    let center = Arc::new(FakeCenter::new());
    let driver = driver(&center, None);
    let first = post(&driver, full(1, SHOWN));
    let second = post(&driver, full(1, SHOWN));
    let asked = center.read(|state| state.asked.clone());
    let posts: Vec<Asked> = asked
        .into_iter()
        .filter(|asked| matches!(asked, Asked::Delegate | Asked::Post))
        .collect();
    assert_eq!(posts, [Asked::Delegate, Asked::Post, Asked::Post]);
    let banners = center.read(|state| state.posted.iter().map(|p| p.is_first).collect::<Vec<_>>());
    assert_eq!(banners, [true, false]);
    drop((first, second));
}

#[test]
fn a_busy_main_thread_holds_no_post() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Delegate);
    }));
    let driver = driver_within(&center, None, Duration::ZERO);
    let _show = post(&driver, full(1, SHOWN));
    assert_eq!(center.read(|state| state.posted.len()), 1);
}

#[test]
fn an_open_dialog_holds_no_end_all() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Authorization);
        state.status = 0;
    }));
    let driver = driver(&center, None);
    let request = driver.call(REQUEST_NOTIFICATIONS, Vec::new());
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert_eq!(request.try_answer(), None, "the user has not answered");
    center.read(|state| state.status = 2);
    center.release();
    assert_eq!(request.answer(), mac_access(true));
}

#[test]
fn a_dialog_that_goes_unanswered_fails() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Authorization);
    }));
    let driver = driver(&center, None);
    let request = driver.call(REQUEST_NOTIFICATIONS, Vec::new());
    driver.wait_for_calls();
    center.drop_held();
    assert!(is_failure(&request.answer()));
}

#[test]
fn the_first_call_alone_sweeps_every_name() {
    let center = Arc::new(FakeCenter::new());
    let driver = driver(&center, None);
    for _ in 0..2 {
        assert_eq!(driver.call(ACCESS, Vec::new()).answer(), mac_access(true));
    }
    assert_eq!(center.read(|state| state.removed.clone()), [[0, 1, 2, 3]]);
}

#[test]
fn an_end_all_leaves_nothing_listed() {
    let center = Arc::new(FakeCenter::new());
    let driver = driver(&center, None);
    let shows: Vec<_> = (1..=4).map(|id| post(&driver, full(id, SHOWN))).collect();
    assert_eq!(center.read(|state| state.list.len()), 4);
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert!(center.read(|state| state.list.is_empty()));
    for show in shows {
        assert_eq!(show.answer(), Ok(vec![0, 3]));
    }
}

#[test]
fn a_mac_has_no_page_for_live_updates() {
    let center = Arc::new(FakeCenter::new());
    let opened = answer(&driver(&center, None), OPEN_PROMOTION_SETTINGS, Vec::new());
    assert_eq!(opened, Ok(vec![0]));
}

#[test]
fn a_program_with_no_identifier_has_none() {
    let center = Arc::new(FakeCenter::with(|state| state.is_available = false));
    let driver = driver(&center, None);
    for (method, payload) in [
        (ACCESS, Vec::new()),
        (REQUEST_NOTIFICATIONS, Vec::new()),
        (SHOW, full(1, SHOWN)),
    ] {
        assert_eq!(
            driver.call(method, payload).answer(),
            Err(PluginError::Missing)
        );
    }
    assert_eq!(end_all(&driver).answer(), Ok(Vec::new()));
    assert!(
        center.read(|state| state.asked.is_empty()),
        "nothing was asked"
    );
}

#[test]
fn a_close_returns_while_the_system_is_silent() {
    let center = Arc::new(FakeCenter::with(|state| state.holds = Some(Asked::Post)));
    let driver = driver(&center, None);
    let _show = driver.call(SHOW, full(1, SHOWN));
    center.wait_until(|state| state.asked.contains(&Asked::Post));
    let (returned_to, returned) = channel();
    driver.close();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            driver.wait_for_hooks();
            let _ = returned_to.send(());
        });
        // The call waits for the system for as long as `LONG`; the close does not.
        returned.recv_timeout(LONG / 2).expect("the close returns");
    });
    // The close removes beside the call that is stuck, and the late post is removed after it.
    center.wait_until(|state| state.removed.len() >= 2);
    let removals = center.read(|state| state.removed.len());
    center.release();
    center.wait_until(|state| state.removed.len() > removals && state.list.is_empty());
}

/// At a quit the main thread, which a first show waits for, is the one that closes the half.
#[test]
fn a_show_that_waited_past_the_close_posts_nothing() {
    for held in [Asked::Status, Asked::Delegate] {
        let center = Arc::new(FakeCenter::with(|state| state.holds = Some(held)));
        let driver = driver(&center, None);
        let _show = driver.call(SHOW, full(1, SHOWN));
        center.wait_until(|state| state.asked.contains(&held));
        driver.close();
        driver.wait_for_hooks();
        center.release();
        driver.wait_for_calls();
        assert!(center.read(|state| state.posted.is_empty()), "{held:?}");
    }
}

/// The close is known before its removal runs.
#[test]
fn a_closing_half_posts_nothing() {
    let center = Arc::new(FakeCenter::with(|state| {
        state.holds = Some(Asked::Delegate)
    }));
    let surface = super::surface(&center, None, LONG);
    let closing = surface.closing();
    let half = crate::half::LiveUpdateHalf::with_surface(Some(surface));
    let driver = framebind_test::plugin::half::HalfDriver::new(Arc::new(half));
    let show = driver.call(SHOW, full(1, SHOWN));
    center.wait_until(|state| state.asked.contains(&Asked::Delegate));
    closing.store(true, std::sync::atomic::Ordering::SeqCst);
    center.release();
    assert!(show.answer().is_err());
    assert!(center.read(|state| state.posted.is_empty()));
}
