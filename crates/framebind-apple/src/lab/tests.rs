//! The lab line and the frame gaps, and the two system calls.

use framebind_host::LabScreen;

use super::usage::Usage;
use super::{FLINGS, LabRun};
use crate::test_support::in_own_process;

const MS: i64 = 1_000_000;

const USAGE: Usage = Usage {
    cpu_us: Some(1_500),
    footprint_bytes: Some(4_096),
};

#[test]
fn the_line_holds_numbers_only() {
    let mut run = LabRun::new(None);
    let line = run.line(5_000 * MS, 7, USAGE);
    assert_eq!(
        line,
        "lab at_ms=0 cpu_us=1500 footprint_bytes=4096 frames=7 longest_us=0 over_12500us=0 \
         over_25000us=0 flings=0"
    );
    for pair in line.strip_prefix("lab ").expect("the word").split(' ') {
        let (_, value) = pair.split_once('=').expect("a pair");
        assert!(value.parse::<i64>().is_ok(), "{pair}");
    }
    let later = run.line(9_000 * MS, 9, USAGE);
    assert!(later.starts_with("lab at_ms=4000 "), "{later}");
}

#[test]
fn a_reading_that_failed_is_minus_one() {
    let failed = Usage {
        cpu_us: None,
        footprint_bytes: None,
    };
    let line = LabRun::new(None).line(0, 0, failed);
    assert!(line.contains("cpu_us=-1 footprint_bytes=-1 "), "{line}");
}

#[test]
fn gaps_count_between_wanted_frames_only() {
    let mut run = LabRun::new(None);
    // 0 to 8 ms: on time at 120 Hz. To 24 ms: 16 ms, late there only. To 54 ms: 30 ms, late at
    // both. The last frame wants no other, so the second of rest after it is no gap.
    for (at_ms, wanted) in [(0, true), (8, true), (24, true), (54, false), (1_054, true)] {
        run.frame(at_ms * MS, wanted);
    }
    let line = run.line(0, 5, USAGE);
    assert!(
        line.contains("longest_us=30000 over_12500us=2 over_25000us=1 "),
        "{line}"
    );
    // The longest gap is the one since the last line; the counts go on.
    run.frame(1_063 * MS, true);
    let line = run.line(0, 6, USAGE);
    assert!(
        line.contains("longest_us=9000 over_12500us=2 over_25000us=1 "),
        "{line}"
    );
}

#[test]
fn a_time_that_goes_back_is_no_gap() {
    let mut run = LabRun::new(None);
    run.frame(i64::MAX, true);
    run.frame(i64::MIN, true);
    let line = run.line(0, 2, USAGE);
    assert!(line.contains("longest_us=0 over_12500us=0 "), "{line}");
}

#[test]
fn only_the_flings_screen_flings() {
    for screen in [None, Some(LabScreen::List), Some(LabScreen::CardFeed)] {
        assert!(!LabRun::new(screen).take_fling(), "{screen:?}");
    }
    let mut run = LabRun::new(Some(LabScreen::ListFlings));
    for _ in 0..FLINGS {
        assert!(run.take_fling());
    }
    assert!(!run.take_fling(), "a fixed number of flings");
    let line = run.line(0, 0, USAGE);
    assert!(line.ends_with(&format!(" flings={FLINGS}")), "{line}");
}

#[test]
fn the_usage_reads_this_process() {
    in_own_process("lab::tests::the_usage_reads_this_process", || {
        let before = Usage::now();
        // Heap that stays touched, and work until the CPU time moves.
        let held = vec![7_u8; 32 << 20];
        let sum: u64 = std::hint::black_box(&held)
            .iter()
            .map(|b| u64::from(*b))
            .sum();
        assert_eq!(sum, 7 * (32 << 20));
        let after = Usage::now();
        let cpu = |usage: Usage| usage.cpu_us.expect("getrusage answers");
        let footprint = |usage: Usage| usage.footprint_bytes.expect("task_info answers");
        assert!(cpu(after) > cpu(before));
        let grown = footprint(after).saturating_sub(footprint(before));
        assert!(grown >= 32 << 20, "the held block counts: {grown} bytes");
        assert!(footprint(after) < 1 << 40, "bytes, and one field");
        drop(held);
    });
}
