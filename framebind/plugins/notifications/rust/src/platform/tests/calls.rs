//! What each call does and answers.

use super::*;
use crate::platform::{ABILITIES, ACCESS, CLEAR, OPEN_SETTINGS, REQUEST_ACCESS, SCHEDULE, SHOW};
use crate::tests::vectors::invalid_requests;

#[test]
fn every_invalid_request_reaches_no_surface() {
    let desk = Desk::new();
    let requests = invalid_requests();
    assert_eq!(requests.len(), 86);
    for (method, payload) in requests {
        let answer = desk.driver.call(method, payload).answer();
        assert_eq!(answer, Err(PluginError::BadMessage), "method {method}");
    }
    assert_eq!(desk.system.take_asked(), []);
    // The fault of a clear is told before anything is owed.
    desk.engine.wait_for_pace_end();
}

#[test]
fn an_unknown_method_is_refused() {
    let desk = Desk::new();
    for method in [0, 9, u32::MAX] {
        assert_eq!(desk.call(method).answer(), Err(PluginError::UnknownMethod));
    }
    assert_eq!(desk.system.take_asked(), []);
}

/// What the system has on screen, and scheduled, for a post with a text at `lock_screen`.
fn given(lock_screen: PostedLockScreen<'_>) -> [Notice; 2] {
    let desk = Desk::new();
    let mut notification = PostedNotification::new("a title");
    notification.text = Some("a text");
    notification.lock_screen = lock_screen;
    let show = wire::show(at(1), &notification).finish();
    desk.driver.call(SHOW, show);
    let schedule = wire::schedule(at(1), 60_000, &notification).finish();
    assert_eq!(desk.driver.call(SCHEDULE, schedule).answer(), done());
    let inside = desk.system.lock();
    [&inside.shown, &inside.scheduled].map(|ids| ids[1].clone().expect("a post"))
}

fn notice(text: Option<&str>) -> Notice {
    Notice {
        title: "a title".to_owned(),
        text: text.map(str::to_owned),
    }
}

#[test]
fn hidden_gives_the_surface_the_title_only() {
    let title_only = [notice(None), notice(None)];
    assert_eq!(given(PostedLockScreen::Hidden), title_only);
}

#[test]
fn the_other_modes_give_the_text() {
    let whole = [notice(Some("a text")), notice(Some("a text"))];
    assert_eq!(given(PostedLockScreen::Shown), whole);
    let public_title = Some("a public title");
    let unless_hidden = PostedLockScreen::ShownUnlessUserHidesContent { public_title };
    assert_eq!(given(unless_hidden), whole);
}

#[test]
fn a_show_is_answered_after_its_interval() {
    let desk = Desk::new();
    let show = desk.shown(1);
    desk.engine.advance_and_look(1_249);
    assert_eq!(show.try_answer(), None);
    desk.engine.advance(1);
    assert_eq!(show.answer(), done());
    desk.engine.wait_for_pace_end();
}

#[test]
fn a_clear_does_not_hurry_the_shows_answer() {
    let desk = Desk::new();
    let show = desk.shown(1);
    assert_eq!(desk.clear().answer(), gone());
    desk.engine.advance_and_look(1_249);
    assert_eq!(show.try_answer(), None);
    desk.engine.advance(1);
    assert_eq!(show.answer(), done());
}

#[test]
fn one_answer_is_held_for_each_id() {
    let desk = Desk::new();
    let first = desk.shown(1);
    desk.shown(1);
    assert_eq!(first.answer(), done());
    desk.shown(2);
    assert_eq!(desk.engine.counts(), (2, 0));
}

#[test]
fn a_show_that_posted_nothing_is_answered_at_once() {
    let desk = Desk::new();
    let answers = [
        (Ok(PostAnswer::NotificationsOff), Ok(vec![1])),
        (Ok(PostAnswer::ChannelOff), Ok(vec![2])),
        (Err(SurfaceError::Failed), failed()),
        (Err(SurfaceError::Unavailable), Err(PluginError::Missing)),
    ];
    for (answer, expected) in answers {
        desk.system.lock().answers.push_back(answer);
        assert_eq!(desk.show(1, "off").answer(), expected);
        desk.system.lock().answers.push_back(answer);
        assert_eq!(desk.schedule(1).answer(), expected);
    }
    assert_eq!(desk.engine.counts(), (0, 0));
}

#[test]
fn a_system_that_schedules_nothing_is_not_asked() {
    let desk = Desk::new();
    desk.system.lock().abilities.schedules_while_closed = false;
    desk.system.removals_go([Fault::Fails]);
    assert_eq!(desk.clear().answer(), failed());
    desk.system.take_asked();
    assert_eq!(desk.schedule(1).answer(), Ok(vec![3]));
    assert_eq!(desk.system.take_asked(), []);
}

#[test]
fn a_system_with_no_dialog_is_not_asked() {
    let desk = Desk::new();
    desk.system.lock().abilities.asks_permission = false;
    let denied = vec![PermissionState::Denied.to_wire()];
    assert_eq!(desk.call(REQUEST_ACCESS).answer(), Ok(denied));
    assert_eq!(desk.system.take_asked(), [Asked::Access]);
}

#[test]
fn a_question_holds_no_call_back() {
    let desk = Desk::new();
    let question = desk.call(REQUEST_ACCESS);
    assert_eq!(desk.clear().answer(), gone(), "the user has not answered");
    let on_access = desk.system.lock().on_access.take().expect("a question");
    assert_eq!(question.try_answer(), None);
    on_access(Ok(PermissionState::Granted));
    let granted = vec![PermissionState::Granted.to_wire()];
    assert_eq!(question.answer(), Ok(granted));
}

#[test]
fn a_question_that_is_dropped_has_failed() {
    let desk = Desk::new();
    let question = desk.call(REQUEST_ACCESS);
    desk.driver.wait_for_calls();
    let on_access = desk.system.lock().on_access.take();
    drop(on_access);
    assert!(question.answer().is_err());
}

#[test]
fn the_other_calls_answer_what_the_surface_says() {
    let desk = Desk::new();
    let denied = vec![PermissionState::Denied.to_wire()];
    assert_eq!(desk.call(ACCESS).answer(), Ok(denied));
    assert_eq!(desk.call(OPEN_SETTINGS).answer(), Ok(vec![1]));
    assert_eq!(
        desk.system.take_asked(),
        [Asked::Access, Asked::OpenSettings]
    );
    assert_eq!(desk.call(ABILITIES).answer(), Ok(vec![1, 0, 1, 0, 0, 1]));
}

#[test]
fn a_surface_has_defaults_for_what_is_not_there() {
    /// A system that only posts and removes, as Linux does.
    struct Small;

    impl NoticeSurface for Small {
        fn abilities(&self) -> SystemAbilities {
            SystemAbilities::none()
        }

        fn access(&self) -> Result<PermissionState, SurfaceError> {
            Ok(PermissionState::Granted)
        }

        fn show(
            &self,
            _: NotificationId,
            _: &PostedNotification<'_>,
            _: LatePost,
        ) -> Result<PostAnswer, SurfaceError> {
            Ok(PostAnswer::Taken)
        }

        fn remove_shown(&self, _: &[NotificationId]) -> Result<Removal, SurfaceError> {
            Ok(Removal::Asked)
        }

        fn remove_scheduled(&self, _: &[NotificationId]) -> Result<(), SurfaceError> {
            Ok(())
        }
    }

    let driver = HalfDriver::new(Arc::new(NoticeEngine::new(|_| Small)));
    let granted = vec![PermissionState::Granted.to_wire()];
    assert_eq!(
        driver.call(REQUEST_ACCESS, Vec::new()).answer(),
        Ok(granted)
    );
    assert_eq!(driver.call(OPEN_SETTINGS, Vec::new()).answer(), Ok(vec![0]));
    assert_eq!(driver.call(CLEAR, Vec::new()).answer(), gone());
}

/// What a surface can do besides scheduling can cost it a look at the system, which no post needs.
#[test]
fn a_post_asks_only_whether_the_system_schedules() {
    struct Costly;

    impl NoticeSurface for Costly {
        fn abilities(&self) -> SystemAbilities {
            panic!("a look at the system")
        }

        fn can_schedule(&self) -> bool {
            false
        }

        fn access(&self) -> Result<PermissionState, SurfaceError> {
            Ok(PermissionState::Granted)
        }

        fn show(
            &self,
            _: NotificationId,
            _: &PostedNotification<'_>,
            _: LatePost,
        ) -> Result<PostAnswer, SurfaceError> {
            Ok(PostAnswer::ChannelOff)
        }

        fn remove_shown(&self, _: &[NotificationId]) -> Result<Removal, SurfaceError> {
            Ok(Removal::Asked)
        }

        fn remove_scheduled(&self, _: &[NotificationId]) -> Result<(), SurfaceError> {
            Ok(())
        }
    }

    let driver = HalfDriver::new(Arc::new(NoticeEngine::new(|_| Costly)));
    assert_eq!(driver.call(CLEAR, Vec::new()).answer(), gone());
    let notification = PostedNotification::new("T");
    let id = NotificationId::new(1);
    // The second removal of the clear is still to come.
    let show = wire::show(id, &notification).finish();
    assert_eq!(driver.call(SHOW, show).answer(), Ok(vec![2]));
    let schedule = wire::schedule(id, 60_000, &notification).finish();
    let not_here = Ok(vec![3]);
    assert_eq!(driver.call(SCHEDULE, schedule).answer(), not_here);
}

#[test]
fn no_text_is_in_an_error_or_a_debug() {
    let desk = Desk::new();
    let shown = desk.show(1, "a secret title");
    desk.driver.wait_for_calls();
    assert_eq!(
        format!("{:?}", desk.engine),
        "NoticeEngine { owes_removal: false, held_answers: 1, running_calls: 0, .. }"
    );
    drop(shown);
    let mut notification = PostedNotification::new("abc");
    notification.text = Some("defgh");
    let public_title = Some("ijkl");
    notification.lock_screen = PostedLockScreen::ShownUnlessUserHidesContent { public_title };
    let printed = [
        format!("{notification:?}"),
        format!("{:?}", notification.channel),
        format!("{:?}", notification.lock_screen),
    ];
    for text in ["abc", "defgh", "ijkl", "default"] {
        assert!(printed.iter().all(|line| !line.contains(text)), "{text}");
    }
    let fixed = [SurfaceError::Failed, SurfaceError::Unavailable].map(|e| e.to_string());
    let sentences = [
        "the system did not carry out the call",
        "the system has no notifications for this program",
    ];
    assert_eq!(fixed, sentences);
}

#[test]
fn nothing_runs_at_rest() {
    let desk = Desk::new();
    assert_eq!(desk.clear().answer(), gone());
    assert_eq!(desk.show(1, "\n").answer(), Err(PluginError::BadMessage));
    desk.engine.wait_for_pace_end();
    assert_eq!(desk.engine.counts(), (0, 0));
}
