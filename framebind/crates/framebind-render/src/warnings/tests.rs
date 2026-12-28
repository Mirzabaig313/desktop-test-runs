use super::*;

const RING: &str = "RingOverflow";
const FENCE: &str = "FenceTimeout";

fn w(kind: &'static str, count: u32) -> Warning {
    Warning { kind, count }
}

fn frames(log: &mut WarningLog, n: u64) {
    for _ in 0..n {
        log.next_frame();
    }
}

#[test]
fn a_first_warning_is_reported_at_once() {
    let mut log = WarningLog::default();
    log.note(RING);
    assert_eq!(log.take(), [w(RING, 1)]);
    assert!(log.take().is_empty(), "taken");
}

#[test]
fn a_warning_long_after_the_last_report_is_reported_again() {
    let mut log = WarningLog::default();
    log.note(RING);
    log.take();
    frames(&mut log, REPORT_EVERY_FRAMES * 3);
    log.note(RING);
    assert_eq!(log.take(), [w(RING, 1)]);
}

#[test]
fn repeats_are_counted_and_reported_once_per_interval() {
    let mut log = WarningLog::default();
    log.note(RING);
    log.take();
    for _ in 1..REPORT_EVERY_FRAMES {
        log.next_frame();
        log.note(RING);
        log.note(RING);
    }
    assert!(log.take().is_empty());
    log.next_frame();
    let count = 2 * (REPORT_EVERY_FRAMES - 1) as u32;
    assert_eq!(log.take(), [w(RING, count)]);
    log.note(RING);
    frames(&mut log, REPORT_EVERY_FRAMES);
    assert_eq!(log.take(), [w(RING, 1)]);
    frames(&mut log, REPORT_EVERY_FRAMES * 2);
    assert!(log.take().is_empty(), "nothing new, nothing reported");
}

#[test]
fn kinds_are_limited_apart() {
    let mut log = WarningLog::default();
    log.note(RING);
    frames(&mut log, 10);
    log.note(FENCE);
    log.note(RING);
    assert_eq!(log.take(), [w(RING, 1), w(FENCE, 1)]);
    frames(&mut log, REPORT_EVERY_FRAMES - 10);
    assert_eq!(
        log.take(),
        [w(RING, 1)],
        "the fence's interval is not over yet"
    );
}

#[test]
fn untaken_reports_of_a_kind_merge() {
    let mut log = WarningLog::default();
    log.note(RING);
    log.note(RING);
    frames(&mut log, REPORT_EVERY_FRAMES);
    log.note(RING);
    frames(&mut log, REPORT_EVERY_FRAMES);
    assert_eq!(log.take(), [w(RING, 3)]);
}

#[test]
fn flush_reports_every_count_at_once() {
    let mut log = WarningLog::default();
    log.note(RING);
    log.take();
    log.note(RING);
    log.note(RING);
    log.note(FENCE);
    log.next_frame();
    log.note(FENCE);
    assert_eq!(log.flush(), [w(FENCE, 2), w(RING, 2)]);
    assert!(log.flush().is_empty(), "nothing left");
}
