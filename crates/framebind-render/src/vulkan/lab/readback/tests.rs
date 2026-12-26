use ash::vk;

use super::{
    BufferFate, IdentityState, Verdict, allowed_identity_check, buffer_fate, check_verdict,
    ordered_verdict, sets_for,
};
use crate::pack::opaque::FrameOrdering;
use crate::pipelines::PipelineSet;
use crate::renderer_config::IdentityCheck;
use crate::vulkan::lab::{LabFailure, after_failed_wait};

const COORDINATES: IdentityCheck = IdentityCheck::Coordinates;
const SELF_CHECK: IdentityCheck = IdentityCheck::SelfCheck;

#[test]
fn an_identity_check_needs_the_lab_override() {
    assert_eq!(
        allowed_identity_check(true, Some(COORDINATES)),
        Some(COORDINATES)
    );
    assert_eq!(
        allowed_identity_check(true, Some(SELF_CHECK)),
        Some(SELF_CHECK)
    );
    assert_eq!(allowed_identity_check(true, None), None);
    assert_eq!(allowed_identity_check(false, Some(COORDINATES)), None);
    assert_eq!(allowed_identity_check(false, Some(SELF_CHECK)), None);
}

#[test]
fn the_coordinates_check_compares_both_sets() {
    // Set A is today's pipelines by name, whatever the backend draws with: with stage 0b on,
    // the backend's own set is the position one.
    assert_eq!(
        sets_for(COORDINATES),
        (PipelineSet::Interpolated, PipelineSet::Position)
    );
}

#[test]
fn the_self_check_compares_a_set_with_itself() {
    assert_eq!(
        sets_for(SELF_CHECK),
        (PipelineSet::Interpolated, PipelineSet::Interpolated)
    );
}

#[test]
fn the_clamp_check_compares_position_with_clamped() {
    // Stage 1 is compared against stage 0b, not against today's pipelines.
    assert_eq!(
        sets_for(IdentityCheck::Clamp),
        (PipelineSet::Position, PipelineSet::Clamped)
    );
}

#[test]
fn buffers_are_wiped_unless_the_gpu_may_run() {
    assert_eq!(buffer_fate(None), BufferFate::WipeAndFree);
    // A failure before the submit, after the wait, or a refused comparison: nothing of the
    // buffers is pending on the GPU, so they hold a rendered frame and must be wiped.
    assert_eq!(
        buffer_fate(Some(&LabFailure::Clean)),
        BufferFate::WipeAndFree
    );
    assert_eq!(
        buffer_fate(Some(&LabFailure::GpuMayStillUse)),
        BufferFate::Keep
    );
}

#[test]
fn a_failed_wait_decides_buffers_like_the_image() {
    let fate = |idle: Result<(), vk::Result>| buffer_fate(Some(&after_failed_wait(idle)));
    assert_eq!(fate(Ok(())), BufferFate::WipeAndFree);
    assert_eq!(
        fate(Err(vk::Result::ERROR_DEVICE_LOST)),
        BufferFate::WipeAndFree
    );
    assert_eq!(
        fate(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY)),
        BufferFate::Keep
    );
}

/// A thousand pixels of one colour, and the same with `count` pixels one level up in green.
fn pair(count: usize) -> (Vec<u8>, Vec<u8>) {
    let a = vec![100_u8; 4_000];
    let mut b = a.clone();
    for pixel in b.as_chunks_mut::<4>().0.iter_mut().take(count) {
        pixel[1] += 1;
    }
    (a, b)
}

#[test]
fn the_verdict_follows_the_check() {
    let (a, same) = pair(0);
    let (_, one_off) = pair(1);
    let verdict = |check, b: &[u8]| check_verdict(check, &a, b, 1_000, 1_000).expect("same size");
    assert!(verdict(COORDINATES, &same).pass);
    assert!(verdict(SELF_CHECK, &same).pass);
    // One pixel of a thousand, one level: within the 0.15% bound, but not byte for byte.
    let off_by_one = verdict(COORDINATES, &one_off);
    assert!(off_by_one.pass);
    assert_eq!(off_by_one.difference.differing_pixels, 1);
    assert!(!verdict(SELF_CHECK, &one_off).pass);
    // Two pixels of a thousand: past the bound.
    let (_, two_off) = pair(2);
    assert!(!verdict(COORDINATES, &two_off).pass);
}

#[test]
fn a_comparison_of_unequal_buffers_is_refused() {
    let (a, _) = pair(0);
    assert!(check_verdict(COORDINATES, &a, &a[..3_996], 1_000, 1_000).is_err());
}

#[test]
fn a_failing_verdict_is_not_masked() {
    let (a, one_off) = pair(1);
    let (_, three_off) = pair(3);
    let mut state = IdentityState::new(COORDINATES);
    let mut note = |b: &[u8]| {
        state.note(check_verdict(COORDINATES, &a, b, 1_000, 1_000).expect("same size"));
    };
    // Three pixels of a thousand fail; a passing frame after it does not replace the failure.
    note(&three_off);
    note(&one_off);
    let line = state.take_line().expect("a verdict is due");
    assert!(
        line.contains("differing_pixels=3 ") && line.ends_with("pass=0"),
        "{line}"
    );
    // Once taken, the next verdict stands alone, and a later failure replaces an earlier one.
    state.note(check_verdict(COORDINATES, &a, &one_off, 1_000, 1_000).expect("same size"));
    assert!(state.take_line().expect("due").ends_with("pass=1"));
    state.note(check_verdict(COORDINATES, &a, &pair(2).1, 1_000, 1_000).expect("same size"));
    state.note(check_verdict(COORDINATES, &a, &three_off, 1_000, 1_000).expect("same size"));
    assert!(
        state
            .take_line()
            .expect("due")
            .contains("differing_pixels=3 ")
    );
}

fn ordered(order: FrameOrdering, b: &[u8]) -> Verdict {
    let (a, _) = pair(0);
    ordered_verdict(IdentityCheck::Opaque, Some(order), &a, b, 1_000, 1_000).expect("same size")
}

#[test]
fn the_opaque_check_notes_each_ordering_apart() {
    let (_, same) = pair(0);
    let (_, off) = pair(1);
    let mut state = IdentityState::new(IdentityCheck::Opaque);
    // Depth differs and runs is equal: both lines are due, one for each comparison.
    state.note(ordered(FrameOrdering::Depth, &off));
    state.note(ordered(FrameOrdering::Runs, &same));
    let lines = state.take_line().expect("verdicts are due");
    let lines: Vec<&str> = lines.lines().collect();
    assert_eq!(
        lines,
        [
            "identity stage=opaque order=depth differing_pixels=1 max_channel_delta=1 pixels=1000 pass=0",
            "identity stage=opaque order=runs differing_pixels=0 max_channel_delta=0 pixels=1000 pass=1",
        ]
    );
    assert_eq!(state.take_line(), None, "the lines are given once");
}

#[test]
fn a_failing_ordering_survives_the_next_frame() {
    let (_, same) = pair(0);
    let (_, off) = pair(1);
    let mut state = IdentityState::new(IdentityCheck::Opaque);
    state.note(ordered(FrameOrdering::Depth, &off));
    state.note(ordered(FrameOrdering::Depth, &same));
    // The other ordering has no say: a passing runs verdict does not hide the depth failure.
    state.note(ordered(FrameOrdering::Runs, &same));
    let lines = state.take_line().expect("verdicts are due");
    assert!(lines.contains("order=depth differing_pixels=1 "), "{lines}");
    assert!(lines.contains("order=runs differing_pixels=0 "), "{lines}");
    // A comparison alone leaves one line.
    state.note(ordered(FrameOrdering::Runs, &same));
    assert_eq!(state.take_line().expect("one line").lines().count(), 1);
}

#[test]
fn the_opaque_check_reads_nothing_back_itself() {
    assert!(!IdentityState::new(IdentityCheck::Opaque).reads_back());
    assert!(!IdentityState::new(IdentityCheck::Partial).reads_back());
    assert!(IdentityState::new(COORDINATES).reads_back());
    assert!(IdentityState::new(SELF_CHECK).reads_back());
    assert!(IdentityState::new(IdentityCheck::Clamp).reads_back());
}

#[test]
fn a_due_verdict_is_given_once() {
    let (a, b) = pair(1);
    let mut state = IdentityState::new(COORDINATES);
    assert_eq!(state.take_line(), None);
    state.note(check_verdict(COORDINATES, &a, &b, 1_000, 1_000).expect("same size"));
    let line = state.take_line().expect("a verdict is due");
    assert_eq!(
        line,
        "identity stage=coordinates differing_pixels=1 max_channel_delta=1 pixels=1000 pass=1"
    );
    assert_eq!(state.take_line(), None, "a line is given once");
    // A newer verdict replaces one nobody took.
    state.note(check_verdict(COORDINATES, &a, &a, 1_000, 1_000).expect("same size"));
    state.note(check_verdict(COORDINATES, &a, &b, 1_000, 1_000).expect("same size"));
    assert!(
        state
            .take_line()
            .expect("due")
            .contains("differing_pixels=1 ")
    );
}
