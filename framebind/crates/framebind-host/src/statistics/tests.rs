use super::*;

#[test]
fn summary_reports_avg_and_p99() {
    let mut s = StatsWindow::default();
    for us in 1..=100 {
        s.record(us, 2 * us);
    }
    let sum = s.summary().expect("100 samples");
    assert_eq!(sum.frames, 100);
    assert_eq!(sum.ui_avg_us, 50);
    assert_eq!(sum.ui_p99_us, 99);
    assert_eq!(sum.render_avg_us, 101);
    assert_eq!(sum.render_p99_us, 198);
}

#[test]
fn empty_stats_have_no_summary() {
    assert_eq!(StatsWindow::default().summary(), None);
}

#[test]
fn window_keeps_only_the_last_samples() {
    let mut s = StatsWindow::default();
    for _ in 0..WINDOW {
        s.record(1_000, 1_000);
    }
    for _ in 0..WINDOW {
        s.record(10, 20);
    }
    let sum = s.summary().expect("full window");
    assert_eq!(sum.frames as usize, WINDOW);
    assert_eq!((sum.ui_avg_us, sum.ui_p99_us), (10, 10));
    assert_eq!((sum.render_avg_us, sum.render_p99_us), (20, 20));
}

#[test]
fn clear_empties_the_window() {
    let mut s = StatsWindow::default();
    s.record(5, 5);
    s.clear();
    assert_eq!(s.summary(), None);
}

/// O-157: the `frames=` line is logged in a build with debug assertions, and in a release
/// build only when the system property reads exactly `1`.
#[test]
fn frame_stats_are_logged_in_a_debug_build_or_when_asked() {
    assert!(frame_stats_logged(true, b""));
    assert!(frame_stats_logged(true, b"0"));
    assert!(!frame_stats_logged(false, b""), "off by default in release");
    assert!(frame_stats_logged(false, b"1"));
    for other in [&b"0"[..], b"true", b"11", b" 1", b"1\0"] {
        assert!(!frame_stats_logged(false, other), "{other:?}");
    }
}
