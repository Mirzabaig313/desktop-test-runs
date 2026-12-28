use std::collections::VecDeque;

use ash::vk;

use super::sequence::{
    FrameKind, MARKER_RGB, MAX_RETENTION_FRAMES, Outcome, Reading, Why, filler_clear, marker_clear,
    reading_of_bytes, retention_line,
};
use super::{
    AFTER_COPY, BEFORE_COPY, BEFORE_HOLD, CheckOps, MAX_CHECK_DRAWS, PendingCopy, Retention,
    allowed_retention_check, check_is_due, judge_and_wipe, look_without_partial_check,
    run_check_draws,
};
use crate::backend::{FrameStats, RenderError, TextureUpload, wiped_by};
use crate::color::Rgba;
use crate::renderer_config::RetentionCheck;
use crate::vulkan::device::HostBuffer;
use crate::vulkan::flow::{FrameLoop, FrameOps};
use crate::vulkan::lab::ImageUse;
use crate::vulkan::select::choose_image_usage;

const SURFACE_USAGE: u32 = 0x1f;
const NO_TRANSFER_SRC: u32 = 0x1e;

#[test]
fn look_is_dropped_beside_a_partial_check() {
    let look = Some(RetentionCheck::Look);
    let bytes = Some(RetentionCheck::Bytes);
    // The partial check adds `TRANSFER_SRC` to the swapchain, which the look check must not have.
    assert_eq!(look_without_partial_check(look, true), None);
    assert_eq!(look_without_partial_check(look, false), look);
    assert_eq!(look_without_partial_check(bytes, true), bytes);
    assert_eq!(look_without_partial_check(bytes, false), bytes);
    assert_eq!(look_without_partial_check(None, true), None);
}

/// `count` pixels of the marker, then `other` pixels of `rest`.
fn pixels(count: usize, other: usize, rest: [u8; 3]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for _ in 0..count {
        bytes.extend([MARKER_RGB[0], MARKER_RGB[1], MARKER_RGB[2], 255]);
    }
    for _ in 0..other {
        bytes.extend([rest[0], rest[1], rest[2], 255]);
    }
    bytes
}

/// Hands out its images in turn, or as `order` says, and records what each frame does. Every
/// acquire must follow a present.
struct Simulated {
    retention: Retention,
    images: u32,
    order: Vec<u32>,
    next: usize,
    held: bool,
    frames: Vec<(u32, FrameKind)>,
    /// `Ok(false)` when there are no more.
    presents: VecDeque<Result<bool, vk::Result>>,
}

impl FrameOps for Simulated {
    fn recreate_swapchain(&mut self) -> Result<(), RenderError> {
        self.next = 0;
        let transfer_src = self.retention.wants_transfer_src();
        self.retention.arm(self.images, SURFACE_USAGE, transfer_src);
        Ok(())
    }

    fn swapchain_extent(&self) -> Option<(u32, u32)> {
        Some((1080, 2400))
    }

    fn surface_extent(&mut self) -> Result<(u32, u32), RenderError> {
        Ok((1080, 2400))
    }

    fn wait_fence(&mut self, _frame: usize) -> Result<(), vk::Result> {
        Ok(())
    }

    unsafe fn acquire(&mut self, _frame: usize) -> Result<(u32, bool), vk::Result> {
        assert!(!self.held, "an image was acquired while another was held");
        self.held = true;
        let image = if self.order.is_empty() {
            u32::try_from(self.next).expect("a small index") % self.images
        } else {
            self.order[self.next.min(self.order.len() - 1)]
        };
        self.next += 1;
        Ok((image, false))
    }

    unsafe fn submit(
        &mut self,
        _frame: usize,
        image: u32,
        _uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError> {
        let kind = self.retention.begin_frame(image);
        self.frames.push((image, kind));
        Ok(FrameStats::default())
    }

    unsafe fn present(&mut self, _image: u32) -> Result<bool, vk::Result> {
        self.held = false;
        let result = self.presents.pop_front().unwrap_or(Ok(false));
        if result.is_ok() {
            self.retention.frame_presented();
        }
        result
    }

    unsafe fn abandon(&mut self, _frame: usize, _image: u32) {
        self.held = false;
    }

    fn warn(&mut self, _kind: &'static str) {}
}

struct Rig {
    flow: FrameLoop,
    ops: Simulated,
}

impl Rig {
    fn new(mode: RetentionCheck, images: u32, order: &[u32]) -> Self {
        let mut retention = Retention::bare(mode);
        let usage = choose_image_usage(retention.wants_transfer_src(), SURFACE_USAGE);
        retention.arm(images, SURFACE_USAGE, usage.transfer_src);
        Rig {
            flow: FrameLoop::default(),
            ops: Simulated {
                retention,
                images,
                order: order.to_vec(),
                next: 0,
                held: false,
                frames: Vec::new(),
                presents: VecDeque::new(),
            },
        }
    }

    fn kinds(&self) -> Vec<FrameKind> {
        self.ops.frames.iter().map(|(_, kind)| *kind).collect()
    }
}

impl CheckOps for Rig {
    fn present_last(&mut self) -> Result<bool, RenderError> {
        let before = self.flow.presented();
        self.flow.draw(&mut self.ops)?;
        Ok(self.flow.presented() != before)
    }

    fn is_running(&self) -> bool {
        self.ops.retention.is_running()
    }

    fn abandon(&mut self, why: Why) {
        self.ops.retention.abandon(why);
    }

    fn arm_count(&self) -> u32 {
        self.ops.retention.arm_count()
    }

    fn drive(&mut self, on: bool) {
        self.ops.retention.drive(on);
    }
}

#[test]
fn an_equal_image_reads_kept() {
    let image = pixels(1_000, 0, [0, 0, 0]);
    assert_eq!(reading_of_bytes(&image, MARKER_RGB), Reading::Kept);
}

#[test]
fn a_changed_image_reads_not_kept() {
    let image = pixels(998, 2, [0, 0, 0]);
    assert_eq!(
        reading_of_bytes(&image, MARKER_RGB),
        Reading::NotKept { differing: 2 }
    );
    let mut near = pixels(10, 0, [0, 0, 0]);
    near[4 * 3 + 1] = 1;
    assert_eq!(
        reading_of_bytes(&near, MARKER_RGB),
        Reading::NotKept { differing: 1 }
    );
    assert_eq!(reading_of_bytes(&[], MARKER_RGB), Reading::Unknown);
    assert_eq!(reading_of_bytes(&[1, 2, 3], MARKER_RGB), Reading::Unknown);
}

#[test]
fn no_transfer_usage_reads_unknown() {
    let usage = choose_image_usage(true, NO_TRANSFER_SRC);
    assert!(!usage.transfer_src);
    assert_eq!(usage.flags, vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw());
    let mut retention = Retention::bare(RetentionCheck::Bytes);
    retention.arm(3, NO_TRANSFER_SRC, usage.transfer_src);
    assert!(!retention.is_running());
    assert_eq!(
        retention.outcome(),
        Some(Outcome::Unknown(Why::NoTransferUsage))
    );
    assert_eq!(
        retention.take_line().as_deref(),
        Some("retention images=3 usage=30 kept=unknown differing=0")
    );
    let granted = choose_image_usage(true, SURFACE_USAGE);
    assert!(granted.transfer_src);
    retention.arm(3, SURFACE_USAGE, granted.transfer_src);
    assert!(retention.is_running());
    assert_eq!(retention.take_line(), None);
}

#[test]
fn the_check_presents_until_the_index_returns() {
    for images in 2..=5_u32 {
        let mut rig = Rig::new(RetentionCheck::Bytes, images, &[]);
        assert!(run_check_draws(&mut rig).is_ok());
        let mut expected = vec![FrameKind::Marker];
        expected.extend((1..images).map(|_| FrameKind::Filler));
        expected.push(FrameKind::CopyThenFiller);
        assert_eq!(rig.kinds(), expected, "{images} images");
        let marker_image = rig.ops.frames[0].0;
        let (copied, _) = *rig.ops.frames.last().expect("frames");
        assert_eq!(copied, marker_image, "{images} images");
        assert!(
            rig.ops.frames[1..rig.ops.frames.len() - 1]
                .iter()
                .all(|(image, _)| *image != marker_image)
        );
        assert_eq!(rig.ops.retention.outcome(), Some(Outcome::Copied));
        assert!(!rig.ops.held, "every acquired image was presented");
    }
}

#[test]
fn the_loop_ends_unknown_past_its_bound() {
    assert_eq!(MAX_RETENTION_FRAMES, 8);
    // The marker's image never comes back.
    let order: Vec<u32> = std::iter::once(0)
        .chain((1..40).map(|n| 1 + n % 2))
        .collect();
    let mut rig = Rig::new(RetentionCheck::Bytes, 3, &order);
    assert!(run_check_draws(&mut rig).is_ok());
    let after_marker = rig.ops.frames.len() - 1;
    assert_eq!(after_marker, MAX_RETENTION_FRAMES as usize);
    assert!(rig.kinds()[1..].iter().all(|k| *k == FrameKind::Filler));
    assert_eq!(
        rig.ops.retention.outcome(),
        Some(Outcome::Unknown(Why::BoundReached))
    );
    assert!(!rig.ops.retention.is_running());
    const { assert!(MAX_CHECK_DRAWS > MAX_RETENTION_FRAMES + 1) };
}

#[test]
fn the_retention_line_is_numbers_only() {
    let readings = [
        (
            Reading::Kept,
            "retention images=3 usage=31 kept=1 differing=0",
        ),
        (
            Reading::NotKept {
                differing: 3_494_608,
            },
            "retention images=3 usage=31 kept=0 differing=3494608",
        ),
        (
            Reading::Unknown,
            "retention images=3 usage=31 kept=unknown differing=0",
        ),
        (
            Reading::Looked { frames: 8 },
            "retention look images=3 usage=31 frames=8",
        ),
        (
            Reading::LookUnknown(Why::BoundReached),
            "retention look images=3 usage=31 frames=unknown reason=bound_reached",
        ),
    ];
    for (reading, expected) in readings {
        let line = retention_line(3, 31, reading);
        assert_eq!(line, expected);
        let mut tokens = line.split(' ');
        assert_eq!(tokens.next(), Some("retention"));
        for token in tokens.filter(|t| *t != "look") {
            let (key, value) = token.split_once('=').expect("key=value");
            let fixed = |b: u8| b.is_ascii_lowercase() || b == b'_';
            assert!(key.bytes().all(fixed), "key {key}");
            let number = value.bytes().all(|b| b.is_ascii_digit());
            let word = (key == "kept" || key == "frames") && value == "unknown";
            let reason = key == "reason" && value.bytes().all(fixed);
            assert!(number || word || reason, "{token}");
        }
    }
}

#[test]
fn the_buffer_is_wiped_after_the_check() {
    let mut memory = pixels(4, 0, [0, 0, 0]);
    let length = memory.len();
    let (reading, wiped) = {
        // SAFETY: `memory` outlives the buffer.
        let mut buffer = unsafe { HostBuffer::over(&mut memory) };
        let mut reading = Reading::Unknown;
        let wiped = wiped_by(|| {
            // SAFETY: no GPU writes the memory.
            reading = unsafe { judge_and_wipe(&mut buffer, MARKER_RGB) };
        });
        (reading, wiped)
    };
    assert_eq!(reading, Reading::Kept);
    assert_eq!(wiped, length, "the whole mapping");
    assert!(memory.iter().all(|&b| b == 0), "no pixel is left");
}

#[test]
fn the_retain_key_needs_the_lab_override() {
    for check in [RetentionCheck::Bytes, RetentionCheck::Look] {
        assert_eq!(allowed_retention_check(true, Some(check)), Some(check));
        assert_eq!(allowed_retention_check(false, Some(check)), None);
    }
    assert_eq!(allowed_retention_check(true, None), None);
    assert_eq!(allowed_retention_check(false, None), None);
}

#[test]
fn the_copy_transitions_from_present_layout() {
    // A copy from `UNDEFINED` could lose the content.
    let (first_from, first_to) = BEFORE_COPY;
    assert_eq!(first_from.layout(), vk::ImageLayout::PRESENT_SRC_KHR);
    assert_eq!(first_to.layout(), vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
    let (back_from, back_to) = AFTER_COPY;
    assert_eq!(back_from.layout(), vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
    assert_eq!(back_to.layout(), vk::ImageLayout::PRESENT_SRC_KHR);
    for use_ in [first_from, first_to, back_from, back_to] {
        assert_ne!(use_.layout(), vk::ImageLayout::UNDEFINED);
    }
    assert_eq!(
        ImageUse::Presentable.stage(),
        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
    );
    assert_eq!(ImageUse::Presentable.access(), vk::AccessFlags::empty());
}

#[test]
fn retain_look_keeps_production_usage() {
    let look = Retention::bare(RetentionCheck::Look);
    assert!(!look.wants_transfer_src());
    assert!(Retention::bare(RetentionCheck::Bytes).wants_transfer_src());
    let usage = choose_image_usage(look.wants_transfer_src(), u32::MAX);
    assert_eq!(usage.flags, vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw());
    assert!(!usage.transfer_src);
    assert_eq!(choose_image_usage(false, u32::MAX), usage);
}

#[test]
fn the_look_check_holds_frames_without_drawing() {
    let mut rig = Rig::new(RetentionCheck::Look, 3, &[]);
    assert!(run_check_draws(&mut rig).is_ok());
    let kinds = rig.kinds();
    assert_eq!(kinds.len(), 1 + MAX_RETENTION_FRAMES as usize);
    assert_eq!(kinds[0], FrameKind::Marker);
    let mut seen = std::collections::HashSet::new();
    for (image, kind) in &rig.ops.frames {
        // An image that was never drawn has nothing to load.
        match kind {
            FrameKind::Hold => assert!(seen.contains(image), "image {image} held before a draw"),
            FrameKind::Marker => {}
            other => panic!("a look frame drew {other:?}"),
        }
        seen.insert(*image);
    }
    assert!(kinds.contains(&FrameKind::Hold));
    assert_eq!(
        rig.ops.retention.outcome(),
        Some(Outcome::Looked {
            frames: MAX_RETENTION_FRAMES
        })
    );
    assert!(!FrameKind::Hold.draws_scene());
}

#[test]
fn a_new_swapchain_ends_the_old_check() {
    let mut rig = Rig::new(RetentionCheck::Bytes, 3, &[]);
    rig.ops.retention.drive(true);
    // The image indices mean nothing for the new swapchain, so the check starts over.
    rig.present_last().expect("the marker frame");
    assert!(rig.ops.retention.is_running());
    rig.ops.retention.arm(2, SURFACE_USAGE, true);
    rig.ops.frames.clear();
    assert!(run_check_draws(&mut rig).is_ok());
    assert_eq!(rig.kinds().first(), Some(&FrameKind::Marker));
    assert_eq!(rig.ops.retention.outcome(), Some(Outcome::Copied));
}

#[test]
fn a_failed_frame_ends_the_check_unknown() {
    let mut rig = Rig::new(RetentionCheck::Bytes, 3, &[]);
    rig.ops.retention.drive(true);
    rig.present_last().expect("the marker frame");
    rig.ops.retention.abandon(Why::FrameFailed);
    assert_eq!(
        rig.ops.retention.outcome(),
        Some(Outcome::Unknown(Why::FrameFailed))
    );
    assert!(!rig.ops.retention.is_running());
    rig.ops.retention.abandon(Why::BoundReached);
    assert_eq!(
        rig.ops.retention.outcome(),
        Some(Outcome::Unknown(Why::FrameFailed))
    );
    assert_eq!(rig.ops.retention.begin_frame(1), FrameKind::Ordinary);
}

#[test]
fn frames_outside_the_check_are_ordinary() {
    let mut retention = Retention::bare(RetentionCheck::Bytes);
    retention.arm(3, SURFACE_USAGE, true);
    assert_eq!(retention.begin_frame(0), FrameKind::Ordinary);
    assert!(retention.is_running());
    retention.drive(true);
    assert_eq!(retention.begin_frame(0), FrameKind::Marker);
}

#[test]
fn the_look_pass_loads_from_the_barriers_layout() {
    use crate::vulkan::pipelines::AttachmentPlan;
    let format = vk::Format::R8G8B8A8_SRGB;
    let look = AttachmentPlan::colour_loaded(format);
    assert_eq!(look.load_op, vk::AttachmentLoadOp::LOAD);
    assert_eq!(look.final_layout, vk::ImageLayout::PRESENT_SRC_KHR);
    let (from, to) = BEFORE_HOLD;
    assert_eq!(from.layout(), vk::ImageLayout::PRESENT_SRC_KHR);
    assert_eq!(to.layout(), look.initial_layout);
    assert!(to.access().contains(
        vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE
    ));
    assert_eq!(
        from.stage(),
        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
    );
    assert_eq!(from.access(), vk::AccessFlags::empty());
    let production = AttachmentPlan::colour(format, vk::ImageLayout::PRESENT_SRC_KHR);
    assert_eq!(production.load_op, vk::AttachmentLoadOp::CLEAR);
    assert_eq!(production.initial_layout, vk::ImageLayout::UNDEFINED);
}

/// Compatible render passes must have identical dependencies.
#[test]
fn the_passes_share_one_dependency() {
    use crate::vulkan::lab::TARGET_FINAL_LAYOUT;
    use crate::vulkan::pipelines::AttachmentPlan;
    let format = vk::Format::R8G8B8A8_SRGB;
    let production = AttachmentPlan::colour(format, vk::ImageLayout::PRESENT_SRC_KHR);
    let others = [
        AttachmentPlan::colour(format, TARGET_FINAL_LAYOUT),
        AttachmentPlan::colour_loaded(format),
    ];
    let want = production.dependency();
    assert_eq!(
        want.dst_access_mask,
        vk::AccessFlags::COLOR_ATTACHMENT_WRITE
    );
    for plan in others {
        let got = plan.dependency();
        assert_eq!(got.src_subpass, want.src_subpass);
        assert_eq!(got.dst_subpass, want.dst_subpass);
        assert_eq!(got.src_stage_mask, want.src_stage_mask);
        assert_eq!(got.dst_stage_mask, want.dst_stage_mask);
        assert_eq!(got.src_access_mask, want.src_access_mask);
        assert_eq!(got.dst_access_mask, want.dst_access_mask);
        assert_eq!(got.dependency_flags, want.dependency_flags);
    }
}

#[test]
fn a_stranded_buffer_refuses_further_checks() {
    let mut memory = pixels(4, 0, [0, 0, 0]);
    let mut retention = Retention::bare(RetentionCheck::Bytes);
    retention.arm(3, SURFACE_USAGE, true);
    assert!(retention.is_running());
    // SAFETY: `memory` outlives the buffer.
    retention.stranded = Some(unsafe { HostBuffer::over(&mut memory) });
    // There is room for one stranded buffer only.
    retention.arm(3, SURFACE_USAGE, true);
    assert!(!retention.is_running());
    assert_eq!(
        retention.outcome(),
        Some(Outcome::Unknown(Why::BufferStranded))
    );
    assert_eq!(
        retention.take_line().as_deref(),
        Some("retention images=3 usage=31 kept=unknown differing=0")
    );
}

#[test]
fn a_rotation_mid_check_completes_the_check() {
    // The swapchain is replaced at the fifth of six draws. The rest needs a new budget.
    let mut rig = Rig::new(RetentionCheck::Bytes, 5, &[]);
    rig.ops.presents = VecDeque::from(vec![
        Ok(false),
        Ok(false),
        Ok(false),
        Ok(false),
        Err(vk::Result::ERROR_OUT_OF_DATE_KHR),
    ]);
    assert!(run_check_draws(&mut rig).is_ok());
    assert_eq!(rig.ops.retention.outcome(), Some(Outcome::Copied));
    assert_eq!(rig.ops.retention.arm_count(), 2);
    let kinds = rig.kinds();
    assert_eq!(kinds.len(), 5 + 6);
    assert_eq!(kinds[5], FrameKind::Marker);
    assert_eq!(kinds.last(), Some(&FrameKind::CopyThenFiller));
    assert!(kinds.len() as u32 > MAX_CHECK_DRAWS);
}

#[test]
fn endless_rotations_end_the_check_unknown() {
    // Every draw replaces the swapchain. The new budgets must run out.
    let mut rig = Rig::new(RetentionCheck::Bytes, 3, &[]);
    rig.ops.presents = VecDeque::from(vec![Err(vk::Result::ERROR_OUT_OF_DATE_KHR); 100]);
    assert!(run_check_draws(&mut rig).is_ok());
    assert_eq!(
        rig.ops.retention.outcome(),
        Some(Outcome::Unknown(Why::BoundReached))
    );
    assert!(rig.ops.frames.len() <= 3 * MAX_CHECK_DRAWS as usize);
}

#[test]
fn a_failed_setup_ends_the_check_unknown() {
    let mut retention = Retention::bare(RetentionCheck::Bytes);
    retention.arm(3, SURFACE_USAGE, true);
    retention.drive(true);
    assert_eq!(retention.begin_frame(0), FrameKind::Marker);
    retention.frame_presented();
    assert_eq!(retention.begin_frame(1), FrameKind::Filler);
    assert_eq!(retention.begin_frame(2), FrameKind::Filler);
    assert_eq!(retention.begin_frame(0), FrameKind::CopyThenFiller);
    assert_eq!(retention.outcome(), Some(Outcome::Copied));
    // The line has to give this reason and not `Copied`.
    retention.setup_failed(Why::CopyFailed);
    assert_eq!(retention.frame_kind(), FrameKind::Ordinary);
    assert_eq!(retention.outcome(), Some(Outcome::Unknown(Why::CopyFailed)));
}

#[test]
fn lab_passes_run_for_app_frames_only() {
    assert!(FrameKind::Ordinary.runs_lab_passes());
    for kind in [
        FrameKind::Marker,
        FrameKind::Filler,
        FrameKind::CopyThenFiller,
        FrameKind::Hold,
    ] {
        assert!(!kind.runs_lab_passes(), "{kind:?}");
    }
    assert!(FrameKind::CopyThenFiller.records_before_pass());
    assert!(FrameKind::Hold.records_before_pass());
    assert!(!FrameKind::Ordinary.records_before_pass());
    assert!(!FrameKind::Marker.records_before_pass());
    assert!(!FrameKind::Filler.records_before_pass());
}

#[test]
fn the_in_between_frames_never_have_the_marker_colour() {
    let clears = [
        Rgba(0, 0, 0, 255),
        Rgba(255, 0, 255, 255),
        Rgba(0, 255, 0, 255),
        Rgba(0, 0, 255, 255),
        Rgba(255, 255, 0, 255),
        Rgba(255, 255, 255, 255),
        Rgba(18, 18, 18, 255),
    ];
    for app in clears {
        let mut retention = Retention::bare(RetentionCheck::Bytes);
        retention.arm(3, SURFACE_USAGE, true);
        retention.drive(true);
        assert_eq!(retention.begin_frame(0), FrameKind::Marker);
        let marker = retention
            .clear_for(FrameKind::Marker, app)
            .expect("a marker");
        retention.frame_presented();
        for (image, kind) in [(1, FrameKind::Filler), (0, FrameKind::CopyThenFiller)] {
            assert_eq!(retention.begin_frame(image), kind);
            let filler = retention.clear_for(kind, app).expect("an empty scene");
            assert_ne!(
                [filler.0, filler.1, filler.2],
                [marker.0, marker.1, marker.2],
                "app {app:?}"
            );
            assert_eq!(filler.3, 255);
        }
        assert_eq!(retention.clear_for(FrameKind::Ordinary, app), None);
    }
    assert_ne!(
        filler_clear(marker_clear(Rgba(0, 0, 0, 255))),
        marker_clear(Rgba(0, 0, 0, 255))
    );
    assert_eq!(filler_clear(Rgba(0, 0, 255, 255)), Rgba(255, 255, 0, 255));
}

#[test]
fn the_byte_check_draws_the_app_again() {
    assert!(Retention::bare(RetentionCheck::Bytes).restores_app_frame());
    assert!(!Retention::bare(RetentionCheck::Look).restores_app_frame());
}

#[test]
fn a_look_check_ending_unknown_has_its_own_line() {
    let mut retention = Retention::bare(RetentionCheck::Look);
    retention.arm(3, SURFACE_USAGE, false);
    retention.drive(true);
    assert_eq!(retention.begin_frame(0), FrameKind::Marker);
    retention.abandon(Why::FrameFailed);
    retention.settle(None);
    assert_eq!(
        retention.take_line().as_deref(),
        Some("retention look images=3 usage=31 frames=unknown reason=frame_failed")
    );
    let mut bytes = Retention::bare(RetentionCheck::Bytes);
    bytes.arm(3, SURFACE_USAGE, true);
    bytes.drive(true);
    bytes.begin_frame(0);
    bytes.abandon(Why::FrameFailed);
    bytes.settle(None);
    assert_eq!(
        bytes.take_line().as_deref(),
        Some("retention images=3 usage=31 kept=unknown differing=0")
    );
}

#[test]
fn a_waiting_copy_is_never_overwritten() {
    let mut memory = pixels(4, 0, [0, 0, 0]);
    let mut retention = Retention::bare(RetentionCheck::Bytes);
    retention.arm(3, SURFACE_USAGE, true);
    assert!(retention.can_start_copy());
    // SAFETY: `memory` outlives the buffer.
    let buffer = unsafe { HostBuffer::over(&mut memory) };
    retention.pending = Some(PendingCopy {
        buffer,
        frame: 0,
        submitted: false,
    });
    // A second copy would replace the first buffer without a wipe.
    assert!(!retention.can_start_copy());
    retention.drive(true);
    retention.begin_frame(0);
    retention.frame_presented();
    retention.begin_frame(1);
    assert_eq!(retention.begin_frame(0), FrameKind::CopyThenFiller);
    retention.setup_failed(Why::CopyFailed);
    assert!(retention.pending.is_some());
    assert_eq!(retention.outcome(), Some(Outcome::Unknown(Why::CopyFailed)));
}

#[test]
fn the_production_dependency_is_pinned() {
    use crate::vulkan::pipelines::AttachmentPlan;
    let production =
        AttachmentPlan::colour(vk::Format::R8G8B8A8_SRGB, vk::ImageLayout::PRESENT_SRC_KHR);
    let got = production.dependency();
    assert_eq!(got.src_subpass, vk::SUBPASS_EXTERNAL);
    assert_eq!(got.dst_subpass, 0);
    assert_eq!(
        got.src_stage_mask,
        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
    );
    assert_eq!(
        got.dst_stage_mask,
        vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
    );
    assert_eq!(got.src_access_mask, vk::AccessFlags::empty());
    assert_eq!(got.dst_access_mask, vk::AccessFlags::COLOR_ATTACHMENT_WRITE);
    assert_eq!(got.dependency_flags, vk::DependencyFlags::empty());
}

#[test]
fn no_kept_scene_means_no_check() {
    assert!(check_is_due(true, true, true));
    // After a purge that kept no scene.
    assert!(!check_is_due(true, true, false));
    assert!(!check_is_due(false, true, true));
    assert!(!check_is_due(true, false, true));
}

#[test]
fn a_hold_frame_has_a_one_pixel_area() {
    use crate::frame::PassPlan;
    use crate::vulkan::partial::PassCommands;
    let full = PassCommands::of(PassPlan::Clear, (1268, 2756));
    assert_eq!((full.area.w, full.area.h), (1268, 2756));
    let hold = PassCommands::held();
    assert_eq!((hold.area.w, hold.area.h), (1, 1));
    assert_eq!((hold.area.x, hold.area.y), (0, 0));
    assert!(hold.load && hold.clear.is_none() && hold.barrier.is_none());
}

#[test]
fn the_marker_never_equals_the_apps_clear() {
    let [r, g, b] = MARKER_RGB;
    let marker = marker_clear(Rgba(10, 20, 30, 255));
    assert_eq!([marker.0, marker.1, marker.2, marker.3], [r, g, b, 255]);
    let other = marker_clear(Rgba(r, g, b, 255));
    assert_ne!([other.0, other.1, other.2], [r, g, b]);
    // Red equals blue, so a BGRA swapchain holds the same bytes.
    for colour in [marker, other] {
        for channel in [colour.0, colour.1, colour.2] {
            assert!(channel == 0 || channel == 255);
        }
        assert_eq!(colour.0, colour.2);
    }
}
