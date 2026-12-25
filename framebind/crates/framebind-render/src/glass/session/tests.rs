//! The floor and the budget, with no GPU.

use std::time::Duration;

use super::{
    GLASS_BUDGET_FRAMES, GLASS_BUDGET_NS, GLASS_BUDGET_SPAN, GLASS_RUN_GAP, GlassSession,
    MIN_GPU_NS, MetalFamilies, ToldTimes, WARN_GLASS_BUDGET, WARN_GLASS_GPU,
};
use crate::warnings::WarningLog;

const BUDGET: u64 = GLASS_BUDGET_NS as u64;
const OVER: u64 = BUDGET + 1;
const MS: Duration = Duration::from_millis(1);

fn started() -> (GlassSession, WarningLog) {
    let mut warnings = WarningLog::default();
    let session = GlassSession::start(true, &mut warnings).expect("a strong GPU draws glass");
    (session, warnings)
}

/// Notes the next `frames` frames of `times`; whether the glass is still on after the last.
fn note(
    session: &mut GlassSession,
    warnings: &mut WarningLog,
    times: &ToldTimes,
    frames: u32,
) -> bool {
    (0..frames).fold(true, |_, _| {
        session.note_frame(Some(times.next()), warnings)
    })
}

/// Notes `frames` frames that have no time.
fn note_none(session: &mut GlassSession, warnings: &mut WarningLog, frames: u32) -> bool {
    (0..frames).fold(true, |_, _| session.note_frame(None, warnings))
}

/// The frame that ends the glass when each takes `gpu_ns`, `gap` apart, among the first `most`. In a thread
/// of its own, where no session has ended.
fn ends_at(gap: Duration, gpu_ns: u64, most: u32) -> Option<u32> {
    let session = std::thread::spawn(move || {
        let (mut session, mut warnings) = started();
        let times = ToldTimes::every(gap, gpu_ns);
        (1..=most).find(|_| !note(&mut session, &mut warnings, &times, 1))
    });
    session.join().expect("the frames were noted")
}

fn kinds(warnings: &mut WarningLog) -> Vec<(&'static str, u32)> {
    warnings.flush().iter().map(|w| (w.kind, w.count)).collect()
}

#[test]
fn the_floor_is_the_a13_or_mac2() {
    for (apple, mac2, draws) in [
        (0, false, false),
        (5, false, false),
        (6, false, true),
        (10, true, true),
        // An Intel Mac, and the GPU of a virtual Mac.
        (0, true, true),
        (5, true, true),
    ] {
        let families = MetalFamilies { apple, mac2 };
        assert_eq!(families.draw_glass(), draws, "{families:?}");
    }
}

#[test]
fn a_weak_gpu_starts_no_glass() {
    let mut warnings = WarningLog::default();
    assert!(GlassSession::start(false, &mut warnings).is_none());
    assert_eq!(kinds(&mut warnings), [(WARN_GLASS_GPU, 1)]);
    // The next backend of the session says nothing more, and gets none whatever it answers.
    assert!(GlassSession::start(false, &mut warnings).is_none());
    assert!(GlassSession::start(true, &mut warnings).is_none());
    assert_eq!(kinds(&mut warnings), []);
}

#[test]
fn budget_trips_after_thirty_frames() {
    let (mut session, mut warnings) = started();
    let last = GLASS_BUDGET_FRAMES - 1;
    let mut over = ToldTimes::steady(OVER);
    assert!(note(&mut session, &mut warnings, &over, last));
    // One frame at the budget ends the run: it is thirty in a row, not thirty in all.
    over.gpu_ns = BUDGET;
    assert!(note(&mut session, &mut warnings, &over, 1));
    over.gpu_ns = OVER;
    assert!(note(&mut session, &mut warnings, &over, last));
    assert_eq!(kinds(&mut warnings), []);
    assert!(
        !note(&mut session, &mut warnings, &over, 1),
        "the thirtieth"
    );
}

#[test]
fn a_run_lasts_half_a_second() {
    // At 120 Hz thirty frames take 232 ms, at 62.5 Hz 464 ms: neither is enough.
    assert_eq!(ends_at(8 * MS, OVER, 200), Some(64));
    assert_eq!(ends_at(16 * MS, OVER, 200), Some(33));
    // Slower than that the thirty decide.
    assert_eq!(ends_at(20 * MS, OVER, 200), Some(GLASS_BUDGET_FRAMES));
    assert_eq!(ends_at(GLASS_RUN_GAP, OVER, 200), Some(GLASS_BUDGET_FRAMES));
    assert_eq!(GLASS_BUDGET_SPAN, 500 * MS);
}

#[test]
fn frames_far_apart_never_end_the_glass() {
    assert_eq!(ends_at(250 * MS, OVER, 100), None, "a caret's blinks");
    assert_eq!(ends_at(GLASS_RUN_GAP + 3 * MS, OVER, 100), None);
    // The pause starts the run again: what came before it does not count.
    let (mut session, mut warnings) = started();
    let mut times = ToldTimes::steady(OVER);
    let last = GLASS_BUDGET_FRAMES - 1;
    assert!(note(&mut session, &mut warnings, &times, last));
    times.gap = 250 * MS;
    assert!(note(&mut session, &mut warnings, &times, 1), "the pause");
    times.gap = 20 * MS;
    assert!(note(&mut session, &mut warnings, &times, last - 1));
    assert!(!note(&mut session, &mut warnings, &times, 1));
}

#[test]
fn a_gpu_that_fills_the_gap_itself_ends_the_glass() {
    // Four frames a second, because the glass takes that long.
    let slow = u64::try_from((240 * MS).as_nanos()).expect("it fits");
    assert_eq!(ends_at(250 * MS, slow, 100), Some(GLASS_BUDGET_FRAMES));
}

#[test]
fn reused_frames_do_not_count() {
    let (mut session, mut warnings) = started();
    let over = ToldTimes::steady(OVER);
    let last = GLASS_BUDGET_FRAMES - 1;
    // A frame with no time neither adds to the run nor ends it.
    assert!(note_none(&mut session, &mut warnings, 100));
    assert!(note(&mut session, &mut warnings, &over, last));
    assert!(note_none(&mut session, &mut warnings, 100));
    assert!(!note(&mut session, &mut warnings, &over, 1));
}

#[test]
fn a_time_under_a_microsecond_is_none() {
    let (mut session, mut warnings) = started();
    let mut times = ToldTimes::steady(OVER);
    assert!(note(
        &mut session,
        &mut warnings,
        &times,
        GLASS_BUDGET_FRAMES - 1
    ));
    for gpu_ns in [0, 1, MIN_GPU_NS - 1] {
        times.gpu_ns = gpu_ns;
        assert!(note(&mut session, &mut warnings, &times, 1));
    }
    times.gpu_ns = OVER;
    assert!(
        !note(&mut session, &mut warnings, &times, 1),
        "the run went on"
    );
}

#[test]
fn budget_warning_noted_once() {
    let (mut session, mut warnings) = started();
    let over = ToldTimes::steady(OVER);
    let frames = 3 * GLASS_BUDGET_FRAMES;
    assert!(!note(&mut session, &mut warnings, &over, frames));
    assert_eq!(kinds(&mut warnings), [(WARN_GLASS_BUDGET, 1)]);
}

#[test]
fn glass_does_not_come_back_in_a_session() {
    let (mut session, mut warnings) = started();
    let mut times = ToldTimes::steady(OVER);
    assert!(!note(
        &mut session,
        &mut warnings,
        &times,
        GLASS_BUDGET_FRAMES
    ));
    times.gpu_ns = MIN_GPU_NS;
    assert!(
        !note(&mut session, &mut warnings, &times, 1000),
        "fast frames"
    );
    assert!(
        !note_none(&mut session, &mut warnings, 1),
        "a frame with no time"
    );
    assert!(
        GlassSession::start(true, &mut warnings).is_none(),
        "a new backend"
    );
    assert_eq!(kinds(&mut warnings), [(WARN_GLASS_BUDGET, 1)]);
}
