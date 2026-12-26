//! The glass pass of a build without the `glass` feature: it holds nothing and does nothing, so every
//! surface is drawn as its fallback quad. The methods are the ones of the real pass (`glass/mod.rs`)
//! that the backend calls.

use std::time::Instant;

use ash::vk;

use super::device::Gpu;
use super::pictures::{PictureSlots, SlotTexture};
use crate::backend::RenderError;
use crate::color::Rgba;
use crate::damage::FrameFacts;
use crate::draw_plan::GlassForm;
use crate::geometry::Size;
use crate::pack::Packed;
use crate::picture_plan::PictureStamps;
use crate::scene::Scene;
use crate::shaders::PictureForm;
use crate::warnings::WarningLog;

/// What the main pass draws one layer's surfaces with: nothing makes one in this build.
pub(super) struct SurfaceDraw {
    pub(super) pipeline: vk::Pipeline,
    pub(super) layout: vk::PipelineLayout,
    pub(super) set: vk::DescriptorSet,
    pub(super) size: Size,
}

/// The passes of the frame, which nothing here is drawn in.
#[expect(dead_code, reason = "the pass that reads it is not in this build")]
pub(super) struct MainPass {
    pub(super) colour_only: vk::RenderPass,
    pub(super) depth: vk::RenderPass,
    pub(super) atlas_set_layout: vk::DescriptorSetLayout,
    pub(super) pictures: PictureForm,
}

/// What a backdrop would be drawn from.
#[expect(dead_code, reason = "the pass that reads it is not in this build")]
pub(super) struct BackdropSource<'a> {
    pub(super) ring: vk::Buffer,
    pub(super) atlases: [Option<(vk::DescriptorSet, u32)>; 2],
    pub(super) pictures: &'a PictureSlots<SlotTexture>,
    pub(super) clear: Rgba,
}

/// No glass pass.
pub(super) struct GlassPass;

impl GlassPass {
    pub(super) fn new() -> GlassPass {
        GlassPass
    }

    pub(super) unsafe fn start(&mut self, _gpu: &Gpu, _warnings: &mut WarningLog) {}

    pub(super) unsafe fn begin(
        &mut self,
        _device: (&Gpu, vk::CommandPool, MainPass),
        _frame: (&Scene, FrameFacts, impl FnOnce() -> PictureStamps),
        _at: (Instant, bool),
        _warnings: &mut WarningLog,
    ) {
    }

    pub(super) fn form(&self) -> GlassForm<'_> {
        GlassForm::Fallback
    }

    pub(super) fn note_packed(&mut self, _packed: Packed) {}

    pub(super) fn commands(&self, _slot: usize) -> Option<vk::CommandBuffer> {
        None
    }

    pub(super) unsafe fn begin_commands(
        &self,
        _d: &ash::Device,
        _slot: usize,
    ) -> Result<Option<vk::CommandBuffer>, RenderError> {
        Ok(None)
    }

    pub(super) unsafe fn record(
        &mut self,
        _gpu: &Gpu,
        _slot: usize,
        _cmd: vk::CommandBuffer,
        _source: &BackdropSource<'_>,
    ) -> Result<(), RenderError> {
        Ok(())
    }

    pub(super) fn submitted(&mut self, _slot: usize) {}

    pub(super) fn frame_drawn(&mut self) {}

    pub(super) fn frame_failed(&mut self) {}

    pub(super) fn forget_backdrops(&mut self) {}

    pub(super) unsafe fn settle(
        &mut self,
        _d: &ash::Device,
        _slot: usize,
        _warnings: &mut WarningLog,
    ) -> Option<u64> {
        None
    }

    pub(super) fn last_gpu_ns(&self) -> Option<u64> {
        None
    }

    pub(super) fn surface_draw(&self, _layer: usize, _pass_b: bool) -> Option<SurfaceDraw> {
        None
    }

    pub(super) fn surface_layout(&self) -> Option<vk::PipelineLayout> {
        None
    }

    pub(super) unsafe fn release_now(
        &mut self,
        _gpu: &Gpu,
        _cmd: vk::CommandBuffer,
    ) -> Result<(), vk::Result> {
        Ok(())
    }

    pub(super) unsafe fn destroy(&mut self, _d: &ash::Device) {}
}
