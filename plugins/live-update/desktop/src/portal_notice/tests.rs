//! What each lock-screen mode posts.

use framebind_plugin_live_update::platform::{PostedContent, PostedLockScreen};

use super::{DisplayHint, Priority, notice};

/// Content with every text set.
fn content(lock_screen: PostedLockScreen<'static>) -> PostedContent<'static> {
    let mut content = PostedContent::new("the title");
    content.text = Some("the text");
    content.chip_text = Some("the chip");
    content.countdown_ms = Some(5_000);
    content.lock_screen = lock_screen;
    content
}

#[test]
fn a_hidden_notice_has_the_title_only() {
    let notice = notice(&content(PostedLockScreen::Hidden), Priority::Normal);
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
        let notice = notice(&content(mode), Priority::Low);
        assert_eq!(notice.title.as_str(), "the title");
        let body = notice.body.as_ref().map(|body| body.as_str());
        assert_eq!(body, Some("the text"));
        assert_eq!(notice.display_hint, hint);
        assert_eq!(notice.priority.name(), "low");
    }
}

#[test]
fn debug_shows_lengths_only() {
    let notice = notice(&content(PostedLockScreen::Shown), Priority::Normal);
    let shown = format!("{notice:?}");
    assert!(shown.contains("title_len: 9"), "{shown}");
    assert!(!shown.contains("the t"), "{shown}");
}
