use ash::vk;

use super::replay::{
    MAX_REPLAY_QUERIES, REPLAY_WINDOW_FRAMES, ReplayState, ReplayWindow, WindowStats,
    allowed_replay_passes, frame_median_ns, pass_times_ns, replay_line,
};
use super::{MAX_REPLAY_TARGET_BYTES, TEXEL_BYTES, fits_target, target_bytes};
use crate::renderer_config::MAX_REPLAY_PASSES;
use crate::vulkan::pipelines::AttachmentPlan;
use crate::vulkan::timing::TimestampClock;

/// A clock of 2 ns per tick over 36 valid bits.
fn clock() -> TimestampClock {
    TimestampClock::for_device(true, 36, 2.0).expect("the device can give times")
}

#[test]
fn replay_passes_are_bounded_by_the_maximum() {
    assert_eq!(MAX_REPLAY_PASSES, 64);
    assert_eq!(allowed_replay_passes(true, 0), 0);
    for passes in 1..=MAX_REPLAY_PASSES {
        assert_eq!(allowed_replay_passes(true, passes), passes);
    }
    for passes in [MAX_REPLAY_PASSES + 1, 100, u8::MAX] {
        assert_eq!(allowed_replay_passes(true, passes), 0, "passes {passes}");
    }
}

#[test]
fn replay_needs_the_lab_override() {
    for passes in [0, 1, 32, MAX_REPLAY_PASSES] {
        assert_eq!(allowed_replay_passes(false, passes), 0, "passes {passes}");
    }
}

#[test]
fn the_queries_cover_every_pass_twice() {
    assert_eq!(MAX_REPLAY_QUERIES, 128);
    assert_eq!(MAX_REPLAY_QUERIES, 2 * usize::from(MAX_REPLAY_PASSES));
}

#[test]
fn window_median_and_percentiles_are_exact() {
    let stats = |values: &[u64]| WindowStats::of(values).expect("a set to count");
    // Odd size: the middle value; ranks round up (nearest rank).
    let odd = stats(&[50, 10, 40, 20, 30]);
    assert_eq!((odd.median_ns, odd.p10_ns, odd.p90_ns), (30, 10, 50));
    // Even size: the mean of the two middle values, not the upper one.
    let even = stats(&[40, 10, 30, 20]);
    assert_eq!((even.median_ns, even.p10_ns, even.p90_ns), (25, 10, 40));
    // A half rounds up.
    assert_eq!(stats(&[1, 2]).median_ns, 2);
    // The full window: ranks 2 and 18 of 20.
    let full: Vec<u64> = (1..=20).rev().map(|n| n * 10).collect();
    let full = stats(&full);
    assert_eq!((full.median_ns, full.p10_ns, full.p90_ns), (105, 20, 180));
    let one = stats(&[7]);
    assert_eq!((one.median_ns, one.p10_ns, one.p90_ns), (7, 7, 7));
}

#[test]
fn an_empty_or_oversized_set_has_no_statistics() {
    assert_eq!(WindowStats::of(&[]), None);
    let too_many = [1_u64; REPLAY_WINDOW_FRAMES + 1];
    assert_eq!(WindowStats::of(&too_many), None);
}

#[test]
fn the_window_fills_then_slides() {
    assert_eq!(REPLAY_WINDOW_FRAMES, 20);
    let mut window = ReplayWindow::new();
    for frame in 1..=19_u64 {
        assert!(!window.push(frame * 100), "frame {frame} fills the window");
        assert_eq!(window.stats(), None, "frame {frame}");
    }
    assert!(window.push(2_000), "the twentieth frame makes a line due");
    let full = window.stats().expect("full after twenty frames");
    // 100, 200, ..., 1900, 2000: the median is the mean of 1000 and 1100.
    assert_eq!(full.median_ns, 1_050);
    // The 21st value pushes the first (100) out: 200 ... 1900, 2000 and 5000. The mean of the
    // 10th and 11th values (1100 and 1200) is 1150.
    assert!(!window.push(5_000));
    let slid = window.stats().expect("still full");
    assert_eq!(slid.median_ns, 1_150);
    assert_eq!(slid.p10_ns, 300);
    // A line is due once for every window's worth of frames.
    for _ in 0..18 {
        assert!(!window.push(1));
    }
    assert!(window.push(1), "the 40th frame");
}

#[test]
fn pass_times_without_timestamps_give_no_number() {
    let mut times = [0_u64; 4];
    assert_eq!(pass_times_ns(clock(), &[], &mut times), None);
    // A pair is a start and an end: an odd count is a read that failed halfway.
    assert_eq!(pass_times_ns(clock(), &[1, 2, 3], &mut times), None);
    // More passes than the caller has room for.
    assert_eq!(pass_times_ns(clock(), &[0; 10], &mut times), None);
}

#[test]
fn pass_times_follow_the_clock() {
    let mut times = [0_u64; 4];
    let count = pass_times_ns(clock(), &[0, 10, 100, 130], &mut times);
    assert_eq!(count, Some(2));
    assert_eq!(times[..2], [20, 60]);
}

#[test]
fn a_result_not_ready_gives_no_median() {
    let not_ready = frame_median_ns(clock(), 3, |_| Err(vk::Result::NOT_READY));
    assert_eq!(not_ready, None);
    let median = frame_median_ns(clock(), 3, |stamps| {
        // Pass times of 10, 30 and 20 ticks, so 20, 60 and 40 ns.
        stamps.copy_from_slice(&[0, 10, 50, 80, 100, 120]);
        Ok(())
    });
    assert_eq!(median, Some(40));
}

#[test]
fn a_median_of_no_passes_is_refused() {
    assert_eq!(frame_median_ns(clock(), 0, |_| Ok(())), None);
    let too_many = MAX_REPLAY_PASSES + 1;
    assert_eq!(frame_median_ns(clock(), too_many, |_| Ok(())), None);
}

#[test]
fn a_due_line_is_given_once() {
    let mut state = ReplayState::new(32);
    for _ in 0..19 {
        state.note(1_000, 7);
    }
    assert_eq!(state.median_ns(), None);
    assert_eq!(state.take_line(), None);
    state.note(1_000, 3_494_608);
    assert_eq!(state.median_ns(), Some(1_000));
    let line = state.take_line().expect("the window is full");
    assert!(line.starts_with("replay passes=32 frames=20 "), "{line}");
    assert!(line.ends_with("surface_px=3494608"), "{line}");
    assert_eq!(state.take_line(), None, "a line is given once");
    assert_eq!(state.median_ns(), Some(1_000), "the median stays");
}

#[test]
fn a_line_holds_the_glass_times_of_its_own_frames() {
    let mut state = ReplayState::new(32).with_glass_times(true);
    let mut line = |glass_ns: &[u64]| {
        for &ns in glass_ns {
            state.note_glass(ns);
        }
        for _ in 0..REPLAY_WINDOW_FRAMES {
            state.note(1_000, 100);
        }
        let line = state.take_line().expect("a line for each window");
        let glass = line.find(" glass_").map(|at| line[at..].to_owned());
        glass.expect("it says something of the glass")
    };
    let none = " glass_median_ns=-- glass_p10_ns=-- glass_p90_ns=--";
    // The first times come two draws late, so the first line has none.
    assert_eq!(line(&[7; 18]), none);
    let times: Vec<u64> = (1..=20).map(|n| n * 100).collect();
    assert_eq!(
        line(&times),
        " glass_median_ns=1050 glass_p10_ns=200 glass_p90_ns=1800"
    );
    // The glass ended: a later line does not repeat the old times.
    assert_eq!(line(&[]), none);
    // Without the switch the line is the one it was.
    let mut plain = ReplayState::new(32);
    plain.note_glass(5);
    for _ in 0..REPLAY_WINDOW_FRAMES {
        plain.note(1_000, 100);
    }
    assert!(!plain.take_line().expect("a line").contains("glass"));
}

#[test]
fn the_line_is_numbers_and_fixed_keys_only() {
    let stats = WindowStats {
        median_ns: 1_050,
        p10_ns: 200,
        p90_ns: 1_800,
    };
    let line = replay_line(32, stats, 3_494_608);
    assert_eq!(
        line,
        "replay passes=32 frames=20 median_ns=1050 p10_ns=200 p90_ns=1800 surface_px=3494608"
    );
    for token in line.split(' ').skip(1) {
        let (key, value) = token.split_once('=').expect("key=value");
        let fixed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
        assert!(key.bytes().all(fixed), "key {key}");
        assert!(!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()));
    }
}

#[test]
fn the_offscreen_size_and_bytes_follow_the_surface() {
    assert_eq!(TEXEL_BYTES, 4);
    // The Poco: 1268 x 2756 x 4 bytes.
    assert_eq!(target_bytes((1268, 2756), TEXEL_BYTES), 13_978_432);
    // The Pixel 6: 1080 x 2400 x 4 bytes.
    assert_eq!(target_bytes((1080, 2400), TEXEL_BYTES), 10_368_000);
    assert_eq!(target_bytes((0, 2400), TEXEL_BYTES), 0);
    assert_eq!(target_bytes((u32::MAX, u32::MAX), TEXEL_BYTES), u64::MAX);
}

#[test]
fn the_offscreen_bound_refuses_a_huge_surface() {
    assert_eq!(MAX_REPLAY_TARGET_BYTES, 64 << 20);
    assert!(fits_target((1268, 2756)));
    // 4096 x 4096 x 4 is exactly the bound.
    assert!(fits_target((4096, 4096)));
    assert!(!fits_target((4097, 4096)));
    assert!(!fits_target((u32::MAX, u32::MAX)));
}

/// Both plans come from the one constructor `AttachmentPlan::colour`, and both render passes
/// are built from a plan by the one function `create_pass_ending_in` (the swapchain's pass
/// calls it with `PRESENT_SRC_KHR`, the lab's with `TARGET_FINAL_LAYOUT`), so the passes can
/// differ in the final layout only. This test checks the plan; that both passes are built from
/// it is by construction, since a render pass needs a device to build.
#[test]
fn the_offscreen_pass_differs_in_layout_only() {
    let format = vk::Format::R8G8B8A8_SRGB;
    let main = AttachmentPlan::colour(format, vk::ImageLayout::PRESENT_SRC_KHR);
    let lab = AttachmentPlan::colour(format, super::TARGET_FINAL_LAYOUT);
    // The lab pass ends in the layout it draws in, so its end changes no layout.
    assert_eq!(
        super::TARGET_FINAL_LAYOUT,
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
    );
    // Every field that decides render pass compatibility is the same, and so are the
    // operations and the initial layout.
    assert_eq!(lab.format, main.format);
    assert_eq!(lab.samples, main.samples);
    assert_eq!(lab.load_op, main.load_op);
    assert_eq!(lab.store_op, main.store_op);
    assert_eq!(lab.stencil_load_op, main.stencil_load_op);
    assert_eq!(lab.stencil_store_op, main.stencil_store_op);
    assert_eq!(lab.initial_layout, main.initial_layout);
    assert_ne!(lab.final_layout, main.final_layout);
    // Whole-value check: with the final layout set alike, the two are equal.
    let alike = AttachmentPlan {
        final_layout: main.final_layout,
        ..lab
    };
    assert_eq!(alike, main);
}

#[test]
fn a_failed_wait_destroys_unless_the_gpu_runs() {
    use super::{LabFailure, after_failed_wait};
    assert!(matches!(after_failed_wait(Ok(())), LabFailure::Clean));
    let lost = after_failed_wait(Err(vk::Result::ERROR_DEVICE_LOST));
    assert!(matches!(lost, LabFailure::Clean));
    let memory = after_failed_wait(Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY));
    assert!(matches!(memory, LabFailure::GpuMayStillUse));
}

#[test]
fn only_a_possibly_running_gpu_strands_the_lab() {
    use super::{LabFailure, after_failed_wait};
    // The one decision `stop_replay` and `replay_once` share: keep the lab and its image for
    // the backend's drop, or destroy them now.
    assert!(!LabFailure::Clean.must_strand());
    assert!(LabFailure::GpuMayStillUse.must_strand());
    let idle = after_failed_wait(Ok(()));
    assert!(!idle.must_strand());
    let lost = after_failed_wait(Err(vk::Result::ERROR_DEVICE_LOST));
    assert!(!lost.must_strand());
    let unknown = after_failed_wait(Err(vk::Result::ERROR_UNKNOWN));
    assert!(unknown.must_strand());
}

#[test]
fn a_pass_count_outside_the_range_is_refused() {
    use super::checked_passes;
    assert!(checked_passes(0).is_err());
    assert!(checked_passes(MAX_REPLAY_PASSES + 1).is_err());
    assert!(checked_passes(u8::MAX).is_err());
    assert!(matches!(checked_passes(1), Ok(1)));
    assert!(matches!(checked_passes(MAX_REPLAY_PASSES), Ok(64)));
}

/// Checks the `ImageUse` mapping only: each use's layout, stage and access, and that the colour
/// use is the layout the lab pass ends in. The barriers as recorded, and their order against the
/// copies and the clear, are not asserted here: session P1b checks them on the device with the
/// validation layer's synchronization checks on.
#[test]
fn the_image_barriers_follow_the_pass_layout() {
    use super::ImageUse;
    // The first barrier after a pass starts from the layout the pass ended in.
    assert_eq!(ImageUse::ColourWrite.layout(), super::TARGET_FINAL_LAYOUT);
    assert_eq!(
        ImageUse::TransferRead.layout(),
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL
    );
    assert_eq!(
        ImageUse::TransferWrite.layout(),
        vk::ImageLayout::TRANSFER_DST_OPTIMAL
    );
    // Each use names its own stage and access, so a barrier orders real work (no stage-less
    // end-of-pass dependency).
    assert_eq!(
        ImageUse::ColourWrite.stage(),
        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
    );
    assert_eq!(
        ImageUse::ColourWrite.access(),
        vk::AccessFlags::COLOR_ATTACHMENT_WRITE
    );
    assert_eq!(
        ImageUse::TransferRead.stage(),
        vk::PipelineStageFlags::TRANSFER
    );
    assert_eq!(
        ImageUse::TransferRead.access(),
        vk::AccessFlags::TRANSFER_READ
    );
    assert_eq!(
        ImageUse::TransferWrite.access(),
        vk::AccessFlags::TRANSFER_WRITE
    );
}

#[test]
fn a_failed_lab_retries_for_the_check_alone() {
    use super::retries_check_alone;
    // Replay and the check both asked for: the check, which needs no GPU time, goes on.
    assert!(retries_check_alone(8, true));
    // Nothing to fall back to: replay alone, the check alone (no replay to drop), neither.
    assert!(!retries_check_alone(8, false));
    assert!(!retries_check_alone(0, true));
    assert!(!retries_check_alone(0, false));
}

#[test]
fn a_lab_for_identity_alone_has_no_passes() {
    use super::lab_passes;
    // Replay not asked for: 0 passes, which is fine when the identity check wants the lab.
    assert!(matches!(lab_passes(0, true), Ok(0)));
    // Nothing asked for at all, or a count outside the range: refused as before.
    assert!(lab_passes(0, false).is_err());
    assert!(lab_passes(MAX_REPLAY_PASSES + 1, true).is_err());
    assert!(lab_passes(MAX_REPLAY_PASSES + 1, false).is_err());
    assert!(matches!(lab_passes(8, true), Ok(8)));
    assert!(matches!(lab_passes(8, false), Ok(8)));
}

#[test]
fn a_cached_memory_type_is_reused_when_allowed() {
    use super::reusable_memory_type;
    // Type 3 is allowed by bits 0b1000 and by every mask that has bit 3.
    assert_eq!(reusable_memory_type(Some(3), 0b1000), Some(3));
    assert_eq!(reusable_memory_type(Some(3), 0b1111), Some(3));
    // The requirements no longer allow it: look it up again.
    assert_eq!(reusable_memory_type(Some(3), 0b0111), None);
    assert_eq!(reusable_memory_type(Some(3), 0), None);
    // Nothing cached yet, and an index no mask can hold.
    assert_eq!(reusable_memory_type(None, u32::MAX), None);
    assert_eq!(reusable_memory_type(Some(32), u32::MAX), None);
}
