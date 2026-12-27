use framebind_core::plugin::{check_outside_text, shows_something};
use framebind_plugin_notifications::Place;
use framebind_test::free_spy::watch;

use super::*;

fn id(number: u32) -> NotificationId {
    NotificationId::new(number)
}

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
fn a_hidden_toast_has_the_title_only() {
    let toast = toast(id(3), &posted(PostedLockScreen::Hidden));
    assert_eq!(toast.id, id(3));
    assert_eq!(toast.title.as_str(), "the title");
    assert!(toast.text.is_none());
}

#[test]
fn the_other_toast_modes_have_the_text() {
    let public_title = Some("the public title");
    for mode in [
        PostedLockScreen::ShownUnlessUserHidesContent { public_title },
        PostedLockScreen::Shown,
    ] {
        let toast = toast(id(3), &posted(mode));
        assert_eq!(toast.title.as_str(), "the title");
        let text = toast.text.as_ref().map(PlainText::as_str);
        assert_eq!(text, Some("the text"));
    }
}

#[test]
fn only_a_silent_toast_has_no_banner() {
    for (importance, is_silent) in [
        (Importance::Silent, true),
        (Importance::Normal, false),
        (Importance::Urgent, false),
    ] {
        let mut posted = posted(PostedLockScreen::Shown);
        posted.channel.importance = importance;
        assert_eq!(toast(id(0), &posted).is_silent, is_silent);
    }
}

#[test]
fn a_toast_brings_back_its_id_and_place() {
    let mut posted = posted(PostedLockScreen::Shown);
    assert_eq!(toast(id(3), &posted).launch, "1;3;0");
    posted.place = Place::new(7);
    assert_eq!(toast(id(23), &posted).launch, "1;23;7");
}

#[test]
fn each_id_has_its_own_tag() {
    for number in 0..24 {
        assert_eq!(id_of(GROUP, &tag(id(number))), Some(id(number)));
    }
    // The names are the same in every version of the app.
    assert_eq!(GROUP, "framebind.notifications");
    assert_eq!(tag(id(7)), "7");
    assert!(GROUP.len() <= 64);
}

#[test]
fn another_name_is_no_id() {
    for tag in ["", "24", "07", "+7", "-1", " 7", "7 ", "4294967303", "x"] {
        assert_eq!(id_of(GROUP, tag), None, "{tag:?}");
    }
    for group in ["", "framebind", "framebind.notifications.x"] {
        assert_eq!(id_of(group, "7"), None, "{group:?}");
    }
}

#[test]
fn a_delay_counts_from_now() {
    let now = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    // 2001-09-09, 01:46:40 UTC, in units of 100 ns from 1601.
    let start = 126_444_736_000_000_000;
    for (after_ms, ticks) in [
        (60_000, 600_000_000),
        (2_592_000_000, 25_920_000_000_000),
        // Sooner than Windows can be told.
        (1, 10_000_000),
        (999, 10_000_000),
        (1_001, 10_010_000),
    ] {
        let time = delivery_time(now, after_ms);
        assert_eq!(time, Some(start + ticks), "{after_ms} ms");
    }
}

#[test]
fn a_clock_before_1970_gives_no_time() {
    let now = UNIX_EPOCH - Duration::from_secs(1);
    assert_eq!(delivery_time(now, 60_000), None);
}

#[test]
fn a_text_that_names_something_is_marked() {
    for text in [
        "ms-resource:Title",
        "ms-resource",
        "MS-Resource://app/Title",
        " \u{a0}ms-resource:Title",
        "{title}",
        " {title} ",
        "{a} and {b}",
        "{}",
    ] {
        let mut posted = PostedNotification::new(text);
        posted.text = Some(text);
        posted.lock_screen = PostedLockScreen::Shown;
        let toast = toast(id(1), &posted);
        let marked = format!("\u{200c}{text}");
        assert_eq!(toast.title.as_str(), marked);
        let text = toast.text.as_ref().map(PlainText::as_str);
        assert_eq!(text, Some(marked.as_str()));
    }
}

#[test]
fn any_other_text_stays_as_it_is() {
    for text in [
        "",
        " ",
        "{",
        "{a} b",
        "a {b}",
        "ms-resourc",
        "my ms-resource:a",
        "ms\u{e9}-resource",
        "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}",
        "<b>a</b> & b",
    ] {
        assert!(matches!(plain(text), PlainText::Same(same) if same == text));
    }
}

#[test]
fn the_mark_is_allowed_and_shows_nothing() {
    let mark = TEXT_MARK.to_string();
    assert_eq!(check_outside_text(&mark, 8), Ok(()));
    assert!(!shows_something(&mark));
}

#[test]
fn a_marked_text_is_wiped() {
    // The marker is in the changed copy only.
    let (len, freed) = watch("\u{200c}{a secret name}", || {
        plain("{a secret name}").as_str().len()
    });
    assert_eq!(len, 18);
    assert_eq!(freed, 0, "no block is freed with the text in it");
}

#[test]
fn a_time_of_windows_is_a_moment() {
    let wall = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    // As in `a_delay_counts_from_now`.
    let start = 126_444_736_000_000_000;
    let now = Instant::now();
    let second = Duration::from_secs(1);
    assert_eq!(due_at(start, wall, now), now);
    assert_eq!(due_at(start + 10_000_000, wall, now), now + second);
    assert_eq!(due_at(start - 10_000_000, wall, now + second), now);
    // Too long ago, or never.
    assert!(due_at(i64::MIN, wall, now) <= now);
    assert!(due_at(i64::MAX, wall, now) >= now);
}
