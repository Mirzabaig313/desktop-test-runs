//! The lab of a build without the `lab` feature: every frame is the app's own, and no check runs.

use ash::vk;

use super::VulkanBackend;
use super::choices::BackendChoices;
use super::partial::PassHandles;
use crate::backend::RenderError;
use crate::color::Rgba;
use crate::frame::PassPlan;
use crate::pack::ARRAYS;
use crate::scene::Scene;

#[derive(Clone, Copy)]
pub(super) struct FrameKind;

impl FrameKind {
    pub(super) fn draws_scene(self) -> bool {
        true
    }

    pub(super) fn runs_lab_passes(self) -> bool {
        true
    }
}

#[expect(dead_code, reason = "a build with no lab has no check to read it")]
pub(super) struct CheckFrame<'a> {
    pub scene: &'a Scene,
    pub clear: Rgba,
    pub offsets: [(u64, u32); ARRAYS],
    pub image: u32,
    pub frame: usize,
    pub plan: PassPlan,
}

/// The calls stay `unsafe` where the real ones are, so that both builds share the call sites.
impl VulkanBackend {
    /// # Safety
    /// None is needed.
    pub(super) unsafe fn start_lab(&mut self, _choices: &BackendChoices) {}

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn destroy_lab(&mut self) {}

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn run_lab_passes(
        &mut self,
        _fi: usize,
        _scene: &Scene,
        _clear: Rgba,
        _offsets: [(u64, u32); ARRAYS],
    ) {
    }

    pub(super) fn lab_before_glass(&mut self) {}

    pub(super) fn lab_note_glass(&mut self, _gpu_ns: Option<u64>) {}

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn replay_drawn_frame(
        &mut self,
        _scene: &Scene,
        _clear: Rgba,
        _offsets: [(u64, u32); ARRAYS],
    ) {
    }

    pub(super) fn lab_holds_glass(&self) -> bool {
        false
    }

    pub(super) fn swapchain_wants_transfer_src(&self) -> bool {
        false
    }

    pub(super) fn arm_retention(&mut self) {}

    pub(super) fn retention_frame_kind(&self) -> FrameKind {
        FrameKind
    }

    pub(super) fn retention_begin_frame(&mut self, _image: u32) -> FrameKind {
        FrameKind
    }

    pub(super) fn retention_clear_for(&mut self, _kind: FrameKind, _app: Rgba) -> Option<Rgba> {
        None
    }

    pub(super) fn retention_submitted(&mut self) {}

    pub(super) fn retention_presented(&mut self) {}

    pub(super) fn run_retention_check<T>(
        &mut self,
        result: Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        result
    }

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn record_retention_frame(
        &mut self,
        _cmd: vk::CommandBuffer,
        _fi: usize,
        _image: u32,
    ) {
    }

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn remake_check_images(&mut self) {}

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn begin_check_frame(&mut self, _fi: usize, _image: u32) {}

    pub(super) fn check_pass_handles(&self, _fi: usize, handles: PassHandles) -> PassHandles {
        handles
    }

    pub(super) fn check_depth_pass(&self, _fi: usize, pass: vk::RenderPass) -> vk::RenderPass {
        pass
    }

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn record_check_commands(
        &mut self,
        _cmd: vk::CommandBuffer,
        _frame: &CheckFrame<'_>,
    ) {
    }

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn finish_check_frame(&mut self, _fi: usize) {}

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn wipe_stranded_tail(&mut self, _fi: usize) {}

    /// # Safety
    /// None is needed.
    pub(super) unsafe fn clear_check_images_now(&mut self) -> Result<(), vk::Result> {
        Ok(())
    }

    pub(super) fn end_check_after_failed_clear(&mut self) {}
}
