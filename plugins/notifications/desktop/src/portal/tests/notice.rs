//! What each lock-screen mode and importance posts, and that no text of it is left in memory.

use framebind_plugin_notifications::Importance;
use framebind_plugin_notifications::platform::{PostedLockScreen, PostedNotification};
use framebind_portal::notification::{DisplayHint, Priority};
use framebind_test::free_spy::watch;

use super::super::notice::notice;

/// A notification with every text set.
fn posted(lock_screen: PostedLockScreen<'static>) -> PostedNotification<'static> {
    let mut posted = PostedNotification::new("the title");
    posted.text = Some("the text");
    posted.channel.name = Some("the channel");
    posted.lock_screen = lock_screen;
    posted
}

/// The engine takes the text out too. This holds with none of its help.
#[test]
fn a_hidden_notice_has_the_title_only() {
    let notice = notice(&posted(PostedLockScreen::Hidden));
    assert_eq!(notice.title.as_str(), "the title");
    assert!(notice.body.is_none());
    assert_eq!(notice.display_hint, Some(DisplayHint::HideOnLockScreen));
}

#[test]
fn the_other_modes_have_the_text() {
    let public_title = Some("the public title");
    let unless_hidden = PostedLockScreen::ShownUnlessUserHidesContent { public_title };
    for (mode, hint) in [
        (unless_hidden, Some(DisplayHint::HideContentOnLockScreen)),
        (PostedLockScreen::Shown, None),
    ] {
        let notice = notice(&posted(mode));
        assert_eq!(notice.title.as_str(), "the title");
        let body = notice.body.as_ref().map(|body| body.as_str());
        assert_eq!(body, Some("the text"));
        assert_eq!(notice.display_hint, hint);
    }
}

#[test]
fn an_importance_is_a_priority() {
    for (importance, priority) in [
        (Importance::Silent, Priority::Low),
        (Importance::Normal, Priority::Normal),
        (Importance::Urgent, Priority::High),
    ] {
        let mut posted = posted(PostedLockScreen::Shown);
        posted.channel.importance = importance;
        assert_eq!(notice(&posted).priority, priority);
    }
}

#[test]
fn no_text_can_start_a_tag_and_a_changed_one_is_wiped() {
    let mut posted = posted(PostedLockScreen::Shown);
    posted.title = "a <b>marked title";
    posted.text = Some("a <b>marked text");
    // The marker is in the changed copies only.
    let (texts, freed) = watch("‹b>marked", || {
        let notice = notice(&posted);
        let body = notice.body.as_ref().expect("a text").as_str().len();
        (notice.title.as_str().len(), body)
    });
    // `‹` is two bytes longer than `<`.
    assert_eq!(texts, (19, 18));
    assert_eq!(freed, 0, "no block is freed with a text in it");
}

#[test]
fn debug_shows_lengths_only() {
    let shown = format!("{:?}", notice(&posted(PostedLockScreen::Shown)));
    assert!(shown.contains("title_len: 9"), "{shown}");
    assert!(!shown.contains("the t"), "{shown}");
}
