//! What a notification holds, and what each answer of the center's means.

use framebind_notice_center::{
    Authorization, Names, NoticeError, NoticeOwner, Removal as Answer, ShowAnswer,
};
use framebind_plugin_notifications::PermissionState;
use framebind_plugin_notifications::platform::{
    PostAnswer, PostedLockScreen, PostedNotification, Removal, SurfaceError,
};

use crate::notice::{NAMES, NotificationsOwner, access, error, notice_of, post_answer, removal};

/// A clear reaches what an earlier version left by its name alone.
#[test]
fn the_names_never_change() {
    assert_eq!(NAMES, Names::new("dev.framebind.notifications.", 24));
}

/// The engine hands over no text with a hidden one; the notice does not rely on it.
#[test]
fn a_hidden_notice_drops_its_text() {
    let mut notification = PostedNotification::new("T");
    notification.text = Some("B");
    assert_eq!(notice_of(&notification).text, None);
    for lock_screen in [
        PostedLockScreen::Shown,
        PostedLockScreen::ShownUnlessUserHidesContent { public_title: None },
    ] {
        notification.lock_screen = lock_screen;
        assert_eq!(notice_of(&notification).text, Some("B"), "{lock_screen:?}");
    }
}

/// The engine makes the second removal and the retry from these.
#[test]
fn only_a_gone_notification_counts_as_done() {
    assert_eq!(removal(Ok(Answer::Done)), Ok(Removal::Done));
    assert_eq!(removal(Ok(Answer::Asked)), Ok(Removal::Asked));
    for failure in [NoticeError::NotRemoved, NoticeError::NoAnswer] {
        assert_eq!(removal(Err(failure)), Err(SurfaceError::Failed));
    }
}

#[test]
fn a_post_is_taken_refused_or_failed() {
    assert_eq!(post_answer(Ok(ShowAnswer::Shown)), Ok(PostAnswer::Taken));
    let off = post_answer(Ok(ShowAnswer::NotificationsOff));
    assert_eq!(off, Ok(PostAnswer::NotificationsOff));
    for failure in [
        NoticeError::NotPosted,
        NoticeError::Closing,
        NoticeError::Removed,
    ] {
        assert_eq!(post_answer(Err(failure)), Err(SurfaceError::Failed));
    }
    assert_eq!(error(NoticeError::NoCenter), SurfaceError::Unavailable);
}

#[test]
fn each_authorization_has_its_state() {
    for (authorization, state) in [
        (Authorization::NotAsked, PermissionState::Denied),
        (Authorization::Denied, PermissionState::Blocked),
        (Authorization::Allowed, PermissionState::Granted),
    ] {
        assert_eq!(access(authorization), state);
    }
}

#[test]
fn the_user_is_asked_for_the_sound() {
    assert!(NotificationsOwner::default().plays_sound());
}
