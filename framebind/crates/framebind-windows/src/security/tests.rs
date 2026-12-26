//! The limits by build, the display affinity and the title bar's rule.

use super::{
    AFFINITY_REFUSED_LINE, ALLOW_SCREENSHOTS, DARK_TITLE_BAR_BUILD, EXCLUDE_FROM_CAPTURE_BUILD,
    Limit, SCREENSHOTS_ALLOWED_LINE, SESSION_UNWATCHED_LINE, WDA_EXCLUDEFROMCAPTURE, WDA_MONITOR,
    WDA_NONE, allows_screenshots, display_affinity, sets_title_bar, start_lines,
};

/// Windows 10 version 1809, the oldest build the host supports.
const OLDEST_BUILD: u32 = 17763;
/// Windows 11 24H2.
const CURRENT_BUILD: u32 = 26100;

#[test]
fn each_limit_is_logged_below_its_build() {
    // The minimums are Microsoft's documented ones.
    assert_eq!(Limit::CaptureMonitor.minimum_build(), 19041, "2004");
    assert_eq!(Limit::LightTitleBar.minimum_build(), 22000, "Windows 11");
    for limit in Limit::ALL {
        let below = start_lines(limit.minimum_build() - 1, false);
        assert!(below.contains(&limit.line()), "{limit:?} below its build");
        let at = start_lines(limit.minimum_build(), false);
        assert!(!at.contains(&limit.line()), "{limit:?} at its build");
    }
    assert_eq!(
        start_lines(OLDEST_BUILD, false),
        ["limit=capture_monitor", "limit=light_title_bar"]
    );
    assert_eq!(start_lines(19045, false), ["limit=light_title_bar"], "22H2");
    assert_eq!(
        start_lines(0, false).len(),
        Limit::ALL.len(),
        "an unread build is the oldest"
    );
}

#[test]
fn no_limit_line_on_a_current_build() {
    assert!(start_lines(CURRENT_BUILD, false).is_empty());
    assert!(start_lines(DARK_TITLE_BAR_BUILD, false).is_empty());
    assert!(start_lines(u32::MAX, false).is_empty());
}

#[test]
fn an_allow_screenshots_build_logs_it() {
    assert_eq!(start_lines(CURRENT_BUILD, true), [SCREENSHOTS_ALLOWED_LINE]);
    assert_eq!(
        start_lines(OLDEST_BUILD, true),
        ["limit=light_title_bar", SCREENSHOTS_ALLOWED_LINE],
        "nothing is kept out of captures, so the capture limit is not written"
    );
    assert!(!start_lines(CURRENT_BUILD, false).contains(&SCREENSHOTS_ALLOWED_LINE));
}

#[test]
fn the_window_is_kept_out_of_captures_by_build() {
    let exclude = |build| display_affinity(build, false);
    assert_eq!(exclude(CURRENT_BUILD), WDA_EXCLUDEFROMCAPTURE);
    assert_eq!(exclude(EXCLUDE_FROM_CAPTURE_BUILD), WDA_EXCLUDEFROMCAPTURE);
    assert_eq!(exclude(EXCLUDE_FROM_CAPTURE_BUILD - 1), WDA_MONITOR);
    assert_eq!(exclude(0), WDA_MONITOR, "an unread build is the oldest");
    assert_eq!(display_affinity(CURRENT_BUILD, true), WDA_NONE);
    assert_eq!(display_affinity(OLDEST_BUILD, true), WDA_NONE);
}

#[test]
fn the_title_bar_follows_the_theme_from_windows_11() {
    assert!(sets_title_bar(DARK_TITLE_BAR_BUILD));
    assert!(sets_title_bar(CURRENT_BUILD));
    assert!(!sets_title_bar(DARK_TITLE_BAR_BUILD - 1));
    assert!(!sets_title_bar(0));
}

#[test]
fn a_release_never_allows_screenshots() {
    assert!(allows_screenshots(true, true));
    assert!(!allows_screenshots(true, false), "the feature in a release");
    assert!(!allows_screenshots(false, true));
    let is_test_build = cfg!(all(feature = "allow-screenshots", debug_assertions));
    assert_eq!(ALLOW_SCREENSHOTS, is_test_build);
}

#[test]
fn the_lines_are_fixed_words() {
    assert_eq!(AFFINITY_REFUSED_LINE, "warning=DisplayAffinity");
    assert_eq!(SESSION_UNWATCHED_LINE, "warning=SessionNotification");
    assert_eq!(super::CRASH_HEAP_LINE, "warning=WerFlags");
    assert_eq!(crate::settings::TEXT_SCALE_LIMIT_LINE, "limit=text_scale");
    assert_eq!(crate::settings::POWER_LIMIT_LINE, "limit=energy_saver");
    assert_eq!(SCREENSHOTS_ALLOWED_LINE, "screenshots=allowed");
}
