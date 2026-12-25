use std::borrow::Cow;

use framebind_core::Rgba;
use framebind_plugin_live_update::Segment;

use super::*;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn only_windows_11_raises_a_balloon() {
    for (build, raises) in [
        ("19045", false),
        ("20348", false),
        ("21999", false),
        ("22000", true),
        ("26100", true),
        ("4294967295", true),
        // Not a build's number, so not known to be Windows 11.
        ("4294967296", false),
        ("", false),
        ("+22000", false),
        ("22000 ", false),
        ("22000\0", false),
        ("-1", false),
    ] {
        assert_eq!(raises_balloons(Some(&units(build))), raises, "{build:?}");
    }
    assert!(!raises_balloons(None), "no build could be read");
    assert!(!raises_balloons(Some(&[0xD800])), "no text");
}

const PUBLIC: PostedLockScreen<'static> = PostedLockScreen::ShownUnlessUserHidesContent {
    public_title: Some("Public"),
};
const NO_PUBLIC_TITLE: PostedLockScreen<'static> =
    PostedLockScreen::ShownUnlessUserHidesContent { public_title: None };

#[test]
fn a_balloon_never_holds_the_title_or_the_text() {
    let name = Some("App");
    assert_eq!(balloon_text(PostedLockScreen::Hidden, name), None);
    assert_eq!(balloon_text(PostedLockScreen::Shown, name), name);
    assert_eq!(balloon_text(PUBLIC, name), Some("Public"));
    assert_eq!(balloon_text(NO_PUBLIC_TITLE, name), name);
}

/// Windows takes a balloon with an empty text as the removal of one.
#[test]
fn a_balloon_with_nothing_to_say_is_none() {
    for name in [None, Some("")] {
        assert_eq!(balloon_text(PostedLockScreen::Shown, name), None);
        assert_eq!(balloon_text(NO_PUBLIC_TITLE, name), None);
    }
    let empty = PostedLockScreen::ShownUnlessUserHidesContent {
        public_title: Some(""),
    };
    assert_eq!(balloon_text(empty, Some("App")), None);
}

#[test]
fn a_text_is_cut_between_characters_and_ends_in_a_nul() {
    let filled = |text: &str| {
        let mut field = [7_u16; 5];
        fill(&mut field, text);
        field
    };
    assert_eq!(filled(""), [0; 5]);
    assert_eq!(filled("ab"), [97, 98, 0, 0, 0]);
    assert_eq!(filled("abcd"), [97, 98, 99, 100, 0]);
    assert_eq!(filled("abcde"), [97, 98, 99, 100, 0]);
    // Two units: the pair fits whole, or not at all.
    assert_eq!(filled("ab\u{1F600}"), [97, 98, 0xD83D, 0xDE00, 0]);
    assert_eq!(filled("abc\u{1F600}"), [97, 98, 99, 0, 0]);
    // Nothing behind the character that did not fit.
    assert_eq!(filled("abc\u{1F600}d"), [97, 98, 99, 0, 0]);
    let mut none: [u16; 0] = [];
    fill(&mut none, "a");
    let mut one = [7];
    fill(&mut one, "a");
    assert_eq!(one, [0]);
}

#[test]
fn the_bar_shows_each_progress() {
    let segment = |length| Segment {
        length,
        color: Rgba(0, 0, 0, 255),
    };
    let journey = Progress::Journey {
        value: 30,
        segments: vec![segment(20), segment(50)],
        points: Vec::new(),
    };
    for (progress, bar) in [
        (Progress::None, Bar::None),
        (Progress::Indeterminate, Bar::Indeterminate),
        (
            Progress::Determinate { value: 0, max: 9 },
            Bar::At { value: 0, max: 9 },
        ),
        (journey, Bar::At { value: 30, max: 70 }),
    ] {
        assert_eq!(Bar::of(&Cow::Borrowed(&progress)), bar);
    }
}

#[test]
fn a_shell_that_may_not_have_answered_is_no_refusal() {
    use Refusal::{NoAnswer, Refused};
    assert_eq!(refusal(0, Taskbar::Answers), Refused);
    assert_eq!(refusal(5, Taskbar::Answers), Refused);
    assert_eq!(refusal(TIMED_OUT, Taskbar::Answers), NoAnswer);
    assert_eq!(refusal(0, Taskbar::Silent), NoAnswer);
    assert_eq!(refusal(TIMED_OUT, Taskbar::Silent), NoAnswer);
    // No shell, so no icon.
    assert_eq!(refusal(0, Taskbar::Missing), Refused);
    assert_eq!(refusal(TIMED_OUT, Taskbar::Missing), Refused);
}

#[test]
fn only_the_apps_own_window_has_the_icon() {
    let class = units("framebind-window");
    let consoles = CONSOLE_CLASSES.map(units);
    let is_app_window = |is_ours, is_visible, has_owner, class: &[u16]| {
        WindowFacts {
            is_ours,
            is_visible,
            has_owner,
            class,
        }
        .is_app_window()
    };
    assert!(is_app_window(true, true, false, &class));
    assert!(is_app_window(true, true, false, &consoles[0][..7]));
    assert!(!is_app_window(false, true, false, &class), "another's");
    assert!(!is_app_window(true, false, false, &class), "hidden");
    assert!(!is_app_window(true, true, true, &class), "a dialog");
    for console in &consoles {
        assert!(!is_app_window(true, true, false, console), "a console");
    }
}
