//! What each method hands the surface and answers, and what a hidden live update holds.

use super::*;
use crate::platform::{END_ALL, OPEN_PROMOTION_SETTINGS, REQUEST_NOTIFICATIONS};
use crate::{LockScreen, Progress};

fn full(lock_screen: LockScreen) -> LiveContent {
    LiveContent {
        title: "Uploading".to_owned(),
        text: Some("2 of 3 done".to_owned()),
        chip_text: Some("40%".to_owned()),
        progress: Progress::Determinate {
            value: 40,
            max: 100,
        },
        countdown_ms: Some(600_000),
        lock_screen,
        stale_after_ms: 180_000,
    }
}

/// The time a surface gets for [`full`]: its countdown's end and a minute more.
const FULL_STALE_AFTER_MS: u32 = 660_000;

fn posted_with(hides: bool, content: &LiveContent) -> LiveContent {
    let desk = Desk::swept();
    desk.screen.lock().hides = hides;
    desk.show(1, content);
    desk.driver.wait_for_calls();
    let (_, posted) = desk.screen.posts().pop().expect("a post");
    posted
}

#[test]
fn a_hidden_one_that_can_show_holds_the_title() {
    let posted = posted_with(false, &full(LockScreen::Hidden));
    let expected = LiveContent {
        text: None,
        chip_text: None,
        countdown_ms: None,
        stale_after_ms: FULL_STALE_AFTER_MS,
        ..full(LockScreen::Hidden)
    };
    assert_eq!(posted, expected);
}

#[test]
fn every_other_content_reaches_the_surface_whole() {
    let private = LockScreen::ShownUnlessUserHidesContent {
        public_title: Some("Upload"),
    };
    for (hides, lock_screen) in [
        (true, LockScreen::Hidden),
        (true, private),
        (true, LockScreen::Shown),
        (false, private),
        (false, LockScreen::Shown),
    ] {
        let content = full(lock_screen);
        let expected = LiveContent {
            stale_after_ms: FULL_STALE_AFTER_MS,
            ..content.clone()
        };
        assert_eq!(posted_with(hides, &content), expected, "{lock_screen:?}");
    }
}

#[test]
fn a_surface_learns_which_show_is_the_first() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    desk.posted(1, "again");
    desk.posted(2, "two");
    desk.end(1);
    desk.posted(1, "a new one");
    assert_eq!(desk.screen.lock().firsts, [true, false, true, true]);
}

#[test]
fn a_permission_question_holds_up_no_call() {
    let desk = Desk::swept();
    desk.posted(1, "one");
    let request = desk.call(REQUEST_NOTIFICATIONS);
    assert_eq!(desk.call(END_ALL).answer(), Ok(Vec::new()));
    assert_eq!(request.try_answer(), None);
    let on_access = desk.screen.lock().on_access.take().expect("asked");
    on_access(Ok(Access::new(false, PromotionAccess::NotAllowed, 0)));
    assert_eq!(request.answer(), Ok(vec![0, 1, 0, 0, 0, 0]));
}

#[test]
fn a_permission_question_dropped_fails() {
    let desk = Desk::swept();
    let request = desk.call(REQUEST_NOTIFICATIONS);
    desk.driver.wait_for_calls();
    let on_access = desk.screen.lock().on_access.take();
    drop(on_access);
    assert!(
        matches!(request.answer(), Err(PluginError::Plugin { code, .. }) if code == HALF_FAILED_CODE)
    );
}

#[test]
fn the_settings_page_answers_whether_it_opened() {
    let desk = Desk::swept();
    assert_eq!(desk.call(OPEN_PROMOTION_SETTINGS).answer(), Ok(vec![1]));
}

/// A platform that has none of it.
struct Nothing;

impl LiveSurface for Nothing {
    fn access(&self) -> Result<Access, PluginError> {
        Err(PluginError::Missing)
    }
    fn request_notifications(&self, on_access: OnAccess) {
        on_access(Err(PluginError::Missing));
    }
    fn open_promotion_settings(&self) -> Result<bool, PluginError> {
        Err(PluginError::Missing)
    }
    fn keeps_off_lock_screen(&self) -> bool {
        false
    }
    fn show(
        &self,
        _: usize,
        _: bool,
        _: &PostedContent<'_>,
        _: LatePost,
    ) -> Result<ShowReply, PluginError> {
        Err(PluginError::Missing)
    }
    fn end(&self, _: usize) -> Result<Removal, PluginError> {
        Ok(Removal::Done)
    }
    fn end_all(&self) -> Result<Removal, PluginError> {
        Ok(Removal::Done)
    }
}

#[test]
fn a_surface_that_cannot_answer_says_so() {
    let driver = HalfDriver::new(Arc::new(LiveUpdateEngine::new(Nothing)));
    let show = wire::show(1, &titled("one")).finish();
    for (method, payload) in [
        (crate::platform::ACCESS, Vec::new()),
        (REQUEST_NOTIFICATIONS, Vec::new()),
        (OPEN_PROMOTION_SETTINGS, Vec::new()),
        (SHOW, show),
    ] {
        let answer = driver.call(method, payload).answer();
        assert_eq!(answer, Err(PluginError::Missing), "method {method}");
    }
    assert_eq!(driver.call(END_ALL, Vec::new()).answer(), Ok(Vec::new()));
}

#[test]
fn an_unknown_method_is_refused() {
    let desk = Desk::new();
    assert_eq!(desk.call(99).answer(), Err(PluginError::UnknownMethod));
    assert!(desk.screen.is_untouched());
}

#[test]
fn debug_prints_no_text() {
    let content = LiveContent {
        title: "SecretTitle".to_owned(),
        text: Some("SecretText".to_owned()),
        ..full(LockScreen::ShownUnlessUserHidesContent {
            public_title: Some("SecretPublic"),
        })
    };
    let desk = Desk::swept();
    desk.show(1, &content);
    desk.driver.wait_for_calls();
    let late = LatePost::new(|| {});
    let debug = format!("{:?} {:?} {late:?}", content.borrowed(), desk.engine);
    assert!(!debug.contains("Secret"), "{debug}");
    assert!(debug.contains("public_title_len: Some(12)"), "{debug}");
    assert!(debug.contains("live: 1, held_answers: 1"), "{debug}");
}
