//! What each lock-screen mode posts, and the texts a notification server could read as markup.

use framebind_plugin_live_update::platform::{PostedContent, PostedLockScreen};
use framebind_test::free_spy::watch;

use super::{Notice, Priority, plain};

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
    let notice = Notice::new(&content(PostedLockScreen::Hidden), Priority::Normal);
    assert_eq!(notice.title.as_str(), "the title");
    assert!(notice.body.is_none());
    assert_eq!(notice.display_hint, Some("hide-on-lock-screen"));
}

#[test]
fn the_other_modes_have_the_text() {
    let public_title = Some("the public title");
    let unless_hidden = PostedLockScreen::ShownUnlessUserHidesContent { public_title };
    for (mode, hint) in [
        (unless_hidden, Some("hide-content-on-lock-screen")),
        (PostedLockScreen::Shown, None),
    ] {
        let notice = Notice::new(&content(mode), Priority::Low);
        assert_eq!(notice.title.as_str(), "the title");
        let body = notice.body.as_ref().map(|body| body.as_str());
        assert_eq!(body, Some("the text"));
        assert_eq!(notice.display_hint, hint);
        assert_eq!(notice.priority.name(), "low");
    }
}

#[test]
fn no_text_can_start_a_tag() {
    for (text, posted) in [
        ("plain", "plain"),
        ("", ""),
        ("3 < 5 & 7 > 5", "3 < 5 & 7 > 5"),
        ("a<", "a<"),
        ("<3", "<3"),
        ("<b>x</b>", "‹b>x‹/b>"),
        (r#"<a href="https://e.x">y"#, r#"‹a href="https://e.x">y"#),
        ("<<IMG src=x>", "<‹IMG src=x>"),
        ("<!-- x", "‹!-- x"),
        ("<?x ?>", "‹?x ?>"),
        ("é<é<i>", "é<é‹i>"),
    ] {
        assert_eq!(plain(text).as_str(), posted, "{text}");
    }
}

#[test]
fn a_changed_text_is_wiped() {
    // The marker is in the changed copy only.
    let (changed, freed) = watch("‹b>marked", || {
        let text = plain("a <i> <b>marked");
        let changed = text.as_str().len();
        drop(text);
        changed
    });
    assert_eq!(changed, "a ‹i> ‹b>marked".len());
    assert_eq!(freed, 0, "no block is freed with the text in it");
}

#[test]
fn debug_shows_lengths_only() {
    let notice = Notice::new(&content(PostedLockScreen::Shown), Priority::Normal);
    let shown = format!("{notice:?}");
    assert!(shown.contains("title_len: 9"), "{shown}");
    assert!(!shown.contains("the t"), "{shown}");
}
