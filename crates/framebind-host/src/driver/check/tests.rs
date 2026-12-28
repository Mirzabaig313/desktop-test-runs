use std::ffi::OsString;

use crate::testing::{lines, recording_log};

use super::*;

fn counts(presented: u64, submitted: u64, at_rest: bool) -> CheckCounts {
    CheckCounts {
        presented,
        submitted,
        empty_ticks: 0,
        at_rest,
    }
}

/// Lets the app settle, and opens the rest window at `counts`.
fn open_window(check: &mut CheckRun, counts: CheckCounts, ticks: u64, info: &dyn Fn(&str)) {
    let settling = check.timer_fired(counts, || panic!("read before the app settled"), info);
    assert_eq!(settling, again(CHECK_SETTLE_MS));
    let resting = check.timer_fired(counts, || Some(ticks), info);
    assert_eq!(resting, again(CHECK_REST_WINDOW_MS));
}

fn again(delay_ms: u32) -> CheckStep {
    CheckStep::Again { delay_ms }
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
    open_window(&mut check, counts(2, 2, true), 7, &info);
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
    open_window(&mut check, counts(3, 3, true), 100, &info);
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
    open_window(&mut check, counts(2, 2, true), 1, &info);
    assert_eq!(lines(&recorded), ["presented=2"]);
}

#[test]
fn a_frame_or_a_tick_while_the_app_settles_starts_the_wait_again() {
    let (recorded, info) = recording_log();
    let mut check = CheckRun::new();
    let unread = || panic!("read before the app settled");
    let step = check.timer_fired(counts(1, 1, true), unread, &info);
    assert_eq!(step, again(CHECK_SETTLE_MS));
    let step = check.timer_fired(counts(1, 1, false), unread, &info);
    assert_eq!(step, again(CHECK_POLL_MS), "it wants a frame");
    let step = check.timer_fired(counts(2, 2, true), unread, &info);
    assert_eq!(step, again(CHECK_SETTLE_MS));
    let ticked = CheckCounts {
        empty_ticks: 1,
        ..counts(2, 2, true)
    };
    let step = check.timer_fired(ticked, unread, &info);
    assert_eq!(step, again(CHECK_SETTLE_MS), "a tick came in between");
    assert!(lines(&recorded).is_empty());
    assert_eq!(
        check.timer_fired(ticked, || Some(1), &info),
        again(CHECK_REST_WINDOW_MS)
    );
}

#[test]
fn an_empty_tick_at_rest_is_counted() {
    let (recorded, info) = recording_log();
    let mut check = CheckRun::new();
    let at = |empty_ticks| CheckCounts {
        empty_ticks,
        ..counts(3, 3, true)
    };
    open_window(&mut check, at(4), 1, &info);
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
    check.timer_fired(counts(1, 1, true), || None, &info);
    assert_eq!(
        check.timer_fired(counts(1, 1, true), || None, &info),
        CheckStep::Finish
    );
    assert_eq!(lines(&recorded), [CPU_TICKS_UNREADABLE_LINE]);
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

/// Windows adds `-Embedding` when a click on a notification starts the program.
#[test]
fn an_argument_of_the_system_changes_nothing() {
    let args = |list: &[&str]| list.iter().map(OsString::from).collect::<Vec<_>>();
    assert!(!check_requested(args(&["gallery", "-Embedding"])));
    assert!(check_requested(args(&["gallery", "-Embedding", "--check"])));
}
