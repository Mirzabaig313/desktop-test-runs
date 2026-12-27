use super::*;

const PERIOD_60_NS: i64 = 16_666_667;
const PERIOD_120_NS: i64 = 8_333_333;

/// Timelines `base`, `base + period`, `base + 2 * period`, ... as the choreographer reports
/// them.
fn timelines(base_ns: i64, period_ns: i64) -> impl Fn(usize) -> i64 {
    move |index| base_ns + period_ns * i64::try_from(index).expect("a small index")
}

#[test]
fn half_a_period_before_the_preferred_time() {
    let expected = timelines(100_000_000, PERIOD_60_NS);
    // E - P/2: held at the composition before E, ready at E.
    assert_eq!(
        desired_present_ns(3, 0, &expected),
        Some(100_000_000 - PERIOD_60_NS as u64 / 2)
    );
}

#[test]
fn the_preferred_index_picks_the_timeline() {
    let expected = timelines(100_000_000, PERIOD_60_NS);
    // Index 1: E is the second time, P the gap to the third.
    assert_eq!(
        desired_present_ns(3, 1, &expected),
        Some((100_000_000 + PERIOD_60_NS) as u64 - PERIOD_60_NS as u64 / 2)
    );
}

#[test]
fn the_last_timeline_has_no_next_one() {
    let expected = timelines(100_000_000, PERIOD_60_NS);
    assert_eq!(desired_present_ns(3, 2, &expected), None);
    assert_eq!(desired_present_ns(1, 0, &expected), None);
}

#[test]
fn a_bad_index_gives_no_time() {
    let never = |index: usize| -> i64 { panic!("timeline {index} read though out of range") };
    assert_eq!(desired_present_ns(0, 0, never), None);
    assert_eq!(desired_present_ns(3, 3, never), None);
    assert_eq!(desired_present_ns(3, usize::MAX, never), None);
}

#[test]
fn the_period_follows_the_refresh_rate() {
    let at_120 = timelines(100_000_000, PERIOD_120_NS);
    assert_eq!(
        desired_present_ns(2, 0, &at_120),
        Some(100_000_000 - PERIOD_120_NS as u64 / 2)
    );
    // A period that changes inside the list: P is the gap after E, not the list's mean.
    let changing = |index: usize| [100_000_000, 100_000_000 + PERIOD_120_NS, 150_000_000][index];
    assert_eq!(
        desired_present_ns(3, 0, changing),
        Some(100_000_000 - PERIOD_120_NS as u64 / 2)
    );
    // E is 108_333_333 and the gap after it 41_666_667, so E - P/2 is 87_500_000.
    assert_eq!(desired_present_ns(3, 1, changing), Some(87_500_000));
}

#[test]
fn times_that_do_not_increase_give_no_time() {
    for next in [100_000_000, 99_000_000, 0, -5, i64::MIN] {
        let expected = move |index: usize| if index == 0 { 100_000_000 } else { next };
        assert_eq!(desired_present_ns(2, 0, expected), None, "next {next}");
    }
}

#[test]
fn a_time_that_is_not_positive_gives_none() {
    for first in [0, -1, i64::MIN] {
        let expected = move |index: usize| if index == 0 { first } else { PERIOD_60_NS };
        assert_eq!(desired_present_ns(2, 0, expected), None, "first {first}");
    }
}

#[test]
fn a_period_beyond_the_bound_gives_no_time() {
    let at_bound = timelines(100_000_000, MAX_PERIOD_NS);
    assert!(desired_present_ns(2, 0, &at_bound).is_some());
    let beyond = timelines(100_000_000, MAX_PERIOD_NS + 1);
    assert_eq!(desired_present_ns(2, 0, &beyond), None);
}

#[test]
fn a_time_before_the_clock_starts_gives_none() {
    // E - P/2 would be below 0.
    let expected = |index: usize| [1_000, 1_000 + MAX_PERIOD_NS][index];
    assert_eq!(desired_present_ns(2, 0, expected), None);
}

#[test]
fn a_result_of_zero_gives_none_and_one_above_gives_a_time() {
    // E = P/2 leaves 0, which is the start of the clock and no time.
    let at_zero = |index: usize| [8_000_000, 24_000_000][index];
    assert_eq!(desired_present_ns(2, 0, at_zero), None);
    let above = |index: usize| [9_000_000, 24_000_000][index];
    assert_eq!(desired_present_ns(2, 0, above), Some(1_500_000));
}

#[test]
fn the_differences_cannot_overflow() {
    let expected = |index: usize| [i64::MAX - 1, i64::MIN][index];
    assert_eq!(desired_present_ns(2, 0, expected), None);
    let expected = |index: usize| [1, i64::MAX][index];
    assert_eq!(desired_present_ns(2, 0, expected), None);
}

// ---- the generation guard ----

#[test]
fn a_post_arrives_once_and_runs() {
    let slot = VsyncSlot::default();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    assert!(slot.arrive(), "the one callback is the current one");
    // The post is spent: a callback that arrives again is not the current one.
    assert!(!slot.arrive());
}

#[test]
fn a_second_post_while_one_waits_posts_nothing() {
    let slot = VsyncSlot::default();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    assert_eq!(slot.begin_post(), PostOutcome::Pending);
    assert!(slot.arrive());
    // Only the one callback was posted: a second arrival would be a bug in the count, and it
    // does nothing.
    assert!(!slot.arrive());
    assert_eq!(slot.begin_post(), PostOutcome::Posted, "free again");
}

#[test]
fn a_cancelled_post_does_nothing_when_it_arrives() {
    let slot = VsyncSlot::default();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    slot.cancel();
    assert!(
        !slot.arrive(),
        "the callback cannot be removed, so it is ignored"
    );
}

#[test]
fn a_post_after_a_cancel_runs_once() {
    let slot = VsyncSlot::default();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    slot.cancel();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    // Two callbacks are queued, the cancelled one first: exactly one runs the frame.
    let runs = [slot.arrive(), slot.arrive()];
    assert_eq!(runs, [false, true]);
    assert!(!slot.arrive());
}

#[test]
fn only_a_current_callback_that_did_not_call_up_posts_again() {
    assert!(!FrameRun::Stale.needs_repost());
    assert!(!FrameRun::Called.needs_repost());
    assert!(FrameRun::NotCalled.needs_repost());
}

#[test]
fn a_failed_call_is_retried_by_the_next_post() {
    let slot = VsyncSlot::default();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    // The callback arrived and was current, then `doFrame` was not called: the activity still
    // waits, and the callback posts again.
    assert!(slot.arrive());
    assert_eq!(slot.begin_post(), PostOutcome::Posted, "the slot is free");
    // The retry's callback is the current one and runs the frame.
    assert!(slot.arrive());
    assert!(!slot.arrive());
}

#[test]
fn a_retry_after_a_cancel_or_a_close_finds_no_slot() {
    let slot = VsyncSlot::default();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    assert!(slot.arrive());
    slot.close();
    assert_eq!(slot.begin_post(), PostOutcome::Closed);
}

#[test]
fn many_cancels_and_posts_keep_the_count() {
    let slot = VsyncSlot::default();
    for _ in 0..5 {
        assert_eq!(slot.begin_post(), PostOutcome::Posted);
        slot.cancel();
    }
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    let runs: Vec<bool> = (0..6).map(|_| slot.arrive()).collect();
    assert_eq!(runs, [false, false, false, false, false, true]);
}

#[test]
fn a_cancel_with_nothing_posted_changes_nothing() {
    let slot = VsyncSlot::default();
    slot.cancel();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    assert!(slot.arrive());
}

#[test]
fn a_closed_slot_refuses_posts_and_ignores_callbacks() {
    let slot = VsyncSlot::default();
    assert_eq!(slot.begin_post(), PostOutcome::Posted);
    slot.close();
    assert!(
        !slot.arrive(),
        "a callback posted before the close does nothing"
    );
    assert_eq!(slot.begin_post(), PostOutcome::Closed);
    assert!(!slot.arrive());
}

#[test]
fn a_closed_slot_forgets_its_kept_time() {
    let slot = VsyncSlot::default();
    slot.keep(FRAME_NS, Some(TIME_NS));
    slot.close();
    assert_eq!(slot.take_for(FRAME_NS), None);
}

// ---- the kept time ----

const FRAME_NS: i64 = 16_666_667;
const TIME_NS: u64 = 25_000_000;

#[test]
fn the_kept_time_goes_to_its_own_frame_once() {
    let slot = VsyncSlot::default();
    slot.keep(FRAME_NS, Some(TIME_NS));
    assert_eq!(slot.take_for(FRAME_NS), Some(TIME_NS));
    assert_eq!(
        slot.take_for(FRAME_NS),
        None,
        "taken: a later frame sends none"
    );
}

#[test]
fn a_frame_of_another_time_takes_none() {
    let slot = VsyncSlot::default();
    slot.keep(FRAME_NS, Some(TIME_NS));
    assert_eq!(slot.take_for(FRAME_NS + 1), None);
    assert_eq!(
        slot.take_for(FRAME_NS),
        None,
        "the frame that did not match cleared it"
    );
}

#[test]
fn nothing_kept_sends_none() {
    let slot = VsyncSlot::default();
    assert_eq!(slot.take_for(FRAME_NS), None);
    slot.keep(FRAME_NS, None);
    assert_eq!(slot.take_for(FRAME_NS), None);
}

#[test]
fn a_newer_keep_replaces_the_older() {
    let slot = VsyncSlot::default();
    slot.keep(FRAME_NS, Some(TIME_NS));
    slot.keep(2 * FRAME_NS, Some(2 * TIME_NS));
    assert_eq!(slot.take_for(FRAME_NS), None);
    slot.keep(2 * FRAME_NS, Some(2 * TIME_NS));
    assert_eq!(slot.take_for(2 * FRAME_NS), Some(2 * TIME_NS));
}

#[test]
fn a_zero_time_is_no_time() {
    let slot = VsyncSlot::default();
    slot.keep(FRAME_NS, Some(0));
    assert_eq!(slot.take_for(FRAME_NS), None);
}

// ---- the heap ----

/// Rule 11: a frame's whole use of the slot (post, arrive, keep, take, cancel) and the time
/// arithmetic make no heap operation.
#[test]
fn the_slot_and_the_time_allocate_nothing() {
    use crate::test_support::heap;
    let slot = VsyncSlot::default();
    let expected = timelines(100_000_000, PERIOD_60_NS);
    let ops = heap::ops_here(|| {
        for n in 0..8_i64 {
            assert_eq!(slot.begin_post(), PostOutcome::Posted);
            assert!(slot.arrive());
            let desired = desired_present_ns(3, 0, &expected);
            slot.keep(n * FRAME_NS, desired);
            assert!(slot.take_for(n * FRAME_NS).is_some());
            assert_eq!(slot.begin_post(), PostOutcome::Posted);
            slot.cancel();
            assert!(!slot.arrive());
        }
    });
    assert_eq!(ops, 0);
}

// ---- the bridge ----

const BRIDGE_KOTLIN: &str =
    include_str!("../../../../android/host/src/main/java/dev/framebind/host/RustBridge.kt");
const EXPORTS: &str = include_str!("../jni_exports/choreographer/mod.rs");
const EXPORT_PREFIX: &str = "pub extern \"system\" fn Java_dev_framebind_host_RustBridge_";

/// The names of the functions `EXPORTS` exports, from `nativeVsyncStart` on.
fn exported() -> Vec<&'static str> {
    EXPORTS
        .lines()
        .filter_map(|line| line.trim().strip_prefix(EXPORT_PREFIX))
        .filter_map(|rest| rest.split('<').next())
        .collect()
}

#[test]
fn the_bridge_declares_the_vsync_exports() {
    let names = exported();
    assert_eq!(
        names,
        [
            "nativeVsyncStart",
            "nativePostVsync",
            "nativeCancelVsync",
            "nativeVsyncTimes",
        ]
    );
    for name in names {
        assert!(
            BRIDGE_KOTLIN.contains(&format!("external fun {name}(")),
            "RustBridge.kt declares no external {name}"
        );
    }
}

#[test]
fn no_vsync_bridge_function_lacks_an_export() {
    let names = exported();
    let declared: Vec<&str> = BRIDGE_KOTLIN
        .lines()
        .filter_map(|line| line.trim().strip_prefix("@JvmStatic external fun "))
        .filter_map(|rest| rest.split('(').next())
        .filter(|name| name.contains("Vsync"))
        .collect();
    assert!(!declared.is_empty());
    for name in declared {
        assert!(names.contains(&name), "{name} has no export");
    }
}
