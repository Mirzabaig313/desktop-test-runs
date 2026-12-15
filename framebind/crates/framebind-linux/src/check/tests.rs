use std::ffi::OsString;

use framebind_host::testing::{lines, recording_log};

use super::*;

fn counts(presented: u64, submitted: u64, at_rest: bool) -> CheckCounts {
    CheckCounts {
        presented,
        submitted,
        empty_ticks: 0,
        at_rest,
    }
}

#[test]
fn the_check_prints_presented_then_the_rest_line() {
    let (recorded, info) = recording_log();
    let mut check = CheckRun::new();
    assert_eq!(
        check.timer_fired(counts(0, 1, true), || Some(7), &info),
        CheckStep::Again {
            delay_ms: CHECK_POLL_MS
        },
        "no frame presented yet"
    );
    assert_eq!(
        check.timer_fired(counts(1, 1, false), || Some(7), &info),
        CheckStep::Again {
            delay_ms: CHECK_POLL_MS
        },
        "presented, but frames still come"
    );
    assert!(lines(&recorded).is_empty());
    assert_eq!(
        check.timer_fired(counts(2, 2, true), || Some(7), &info),
        CheckStep::Again {
            delay_ms: CHECK_REST_WINDOW_MS
        }
    );
    assert_eq!(
        check.timer_fired(counts(2, 2, true), || Some(7), &info),
        CheckStep::Finish
    );
    assert_eq!(
        lines(&recorded),
        ["presented=2", "rest_frames=0 rest_cpu_ticks=0"]
    );
}

#[test]
fn rest_window_frames_and_ticks_are_counted() {
    let (recorded, info) = recording_log();
    let mut check = CheckRun::new();
    check.timer_fired(counts(3, 3, true), || Some(100), &info);
    assert_eq!(
        check.timer_fired(counts(5, 5, true), || Some(104), &info),
        CheckStep::Finish
    );
    assert_eq!(
        lines(&recorded),
        ["presented=3", "rest_frames=2 rest_cpu_ticks=4"]
    );
}

#[test]
fn a_frame_in_flight_delays_the_rest_window() {
    let (recorded, info) = recording_log();
    let mut check = CheckRun::new();
    assert_eq!(
        check.timer_fired(counts(1, 2, true), || Some(1), &info),
        CheckStep::Again {
            delay_ms: CHECK_POLL_MS
        },
        "the second frame is not presented"
    );
    assert!(lines(&recorded).is_empty());
    check.timer_fired(counts(2, 2, true), || Some(1), &info);
    assert_eq!(lines(&recorded), ["presented=2"]);
}

#[test]
fn an_empty_tick_at_rest_is_counted() {
    let (recorded, info) = recording_log();
    let mut check = CheckRun::new();
    let at = |empty_ticks| CheckCounts {
        empty_ticks,
        ..counts(3, 3, true)
    };
    check.timer_fired(at(4), || Some(1), &info);
    check.timer_fired(at(6), || Some(1), &info);
    assert_eq!(
        lines(&recorded),
        ["presented=3", "rest_frames=2 rest_cpu_ticks=0"]
    );
}

#[test]
fn no_renderer_never_counts_as_presented() {
    let (recorded, info) = recording_log();
    let mut check = CheckRun::new();
    assert_eq!(
        check.timer_fired(counts(u64::MAX, 0, true), || Some(1), &info),
        CheckStep::Again {
            delay_ms: CHECK_POLL_MS
        }
    );
    assert!(lines(&recorded).is_empty());
}

#[test]
fn unreadable_cpu_ticks_end_the_check() {
    let (recorded, info) = recording_log();
    let mut check = CheckRun::new();
    assert_eq!(
        check.timer_fired(counts(1, 1, true), || None, &info),
        CheckStep::Finish
    );
    assert_eq!(lines(&recorded), [CPU_TICKS_UNREADABLE_LINE]);
}

#[test]
fn the_cpu_ticks_are_utime_plus_stime() {
    // `comm` may hold spaces and parentheses: the fields are read after the last `)`.
    let stat = b"4242 (a (b) c) S 1 4242 4242 0 -1 4194560 1200 0 3 0 17 5 0 0 20 0 3 0 99 \
                 1000 200 18446744073709551615\n";
    assert_eq!(cpu_ticks(stat), Some(22));
}

#[test]
fn a_malformed_stat_line_is_refused() {
    assert_eq!(cpu_ticks(b""), None);
    assert_eq!(
        cpu_ticks(b"4242 (gallery S 1"),
        None,
        "no closing parenthesis"
    );
    assert_eq!(cpu_ticks(b"4242 (gallery) S 1 2 3"), None, "too few fields");
    assert_eq!(
        cpu_ticks(b"4242 (g) S 1 1 1 0 -1 0 0 0 0 0 x 5 0"),
        None,
        "a field that is not a number"
    );
    assert_eq!(
        cpu_ticks(b"4242 (g) S 1 1 1 0 -1 0 0 0 0 0 18446744073709551615 5 0"),
        None,
        "a sum past u64"
    );
}

#[test]
fn the_check_argument_turns_the_check_on() {
    let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
    assert!(check_requested(args(&["gallery", "--check"])));
    assert!(!check_requested(args(&["gallery"])));
    assert!(
        !check_requested(args(&["--check"])),
        "the program's own name is not an argument"
    );
    assert!(!check_requested(args(&["gallery", "--checked"])));
}
