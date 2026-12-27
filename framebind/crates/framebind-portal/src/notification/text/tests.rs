//! The texts a notification server could read as markup, and what `Debug` shows of a notification.

use framebind_test::free_spy::{FreeSpy, watch};

use super::{Notice, Priority, TapAction, plain};

/// Lets a test see a block that is freed with a text in it.
#[global_allocator]
static SPY: FreeSpy = FreeSpy;

#[test]
fn no_text_can_start_a_tag() {
    for (text, posted) in [
        ("plain", "plain"),
        ("", ""),
        ("5 & 7 > 5", "5 & 7 > 5"),
        ("3 < 5", "3 ‹ 5"),
        ("a<", "a‹"),
        ("<3", "‹3"),
        ("<b>x</b>", "‹b>x‹/b>"),
        (r#"<a href="https://e.x">y"#, r#"‹a href="https://e.x">y"#),
        ("<<IMG src=x>", "‹‹IMG src=x>"),
        ("<!-- x", "‹!-- x"),
        ("<?x ?>", "‹?x ?>"),
        ("é<é<i>", "é‹é‹i>"),
        // Spaces that a reader of markup can skip.
        ("< a href=x>", "‹ a href=x>"),
        ("<\ta>", "‹\ta>"),
        ("<\nimg>", "‹\nimg>"),
        ("<\u{a0}b>", "‹\u{a0}b>"),
        ("<\0b>", "‹\0b>"),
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
fn a_priority_has_the_portals_word() {
    let words = [Priority::Low, Priority::Normal, Priority::High].map(Priority::name);
    assert_eq!(words, ["low", "normal", "high"]);
}

#[test]
fn a_notice_has_no_action_by_itself() {
    let mut notice = Notice::new(plain("T"), Priority::Low);
    assert_eq!(notice.tap_action, None);
    notice.tap_action = Some(TapAction::new("open", (1, 2)));
    let shown = format!("{notice:?}");
    assert!(shown.contains("(1, 2)"), "{shown}");
}

#[test]
fn debug_shows_no_text() {
    let mut notice = Notice::new(plain("the title"), Priority::Low);
    notice.body = Some(plain("<b>marked"));
    let shown = format!("{notice:?}");
    assert!(shown.contains("title_len: 9"), "{shown}");
    assert!(shown.contains("body_len: Some(11)"), "{shown}");
    assert!(
        !shown.contains("the t") && !shown.contains("marked"),
        "{shown}"
    );
}
