//! The calls that [`VulkanBackend`] makes for its picture slots.

use ash::vk;

use super::super::VulkanBackend;
use super::PictureCopies;
use super::gpu::{VulkanPictureOps, create_picture_pool};
use crate::backend::{RenderError, TextureUpload};
use crate::draw_plan::PlannedFrame;

/// A macro, so that only single fields are borrowed and `pictures` stays free.
macro_rules! picture_ops {
    ($backend:expr, $cmd:expr, $staging:expr) => {
        VulkanPictureOps {
            gpu: &$backend.gpu,
            pipelines: &$backend.pipelines,
            frames: &$backend.frames,
            cmd: $cmd,
            staging: $staging,
        }
    };
}

impl VulkanBackend {
    /// Queues `uploads` after those not drawn yet.
    pub(in crate::vulkan) fn queue_frame_uploads(&mut self, uploads: Vec<TextureUpload>) {
        let warnings = &mut self.warnings;
        let max_side = self.gpu.limits.max_image_dimension2_d;
        self.pictures
            .queue_with_atlases(&mut self.flow.pending, uploads, max_side, &mut |kind| {
                warnings.note(kind)
            });
    }

    /// Makes the descriptor pool of the picture slots.
    ///
    /// # Safety
    /// `init` made the device and the pipelines.
    pub(in crate::vulkan) unsafe fn start_pictures(&mut self) -> Result<(), RenderError> {
        // SAFETY: this function's contract.
        let (pool, sets) = unsafe { create_picture_pool(&self.gpu.device, &self.pipelines) }?;
        self.pictures.give_sets(pool, &sets);
        Ok(())
    }

    /// [`PictureSlots::settle`](super::PictureSlots::settle).
    ///
    /// # Safety
    /// The fence of the last submission of frame `frame` has signalled.
    pub(in crate::vulkan) unsafe fn settle_pictures(&mut self, frame: usize) {
        let mut ops = picture_ops!(self, vk::CommandBuffer::null(), vk::Buffer::null());
        // SAFETY: this function's contract.
        unsafe { self.pictures.settle(&mut ops, frame) };
    }

    /// [`PictureSlots::apply`](super::PictureSlots::apply), recording into `cmd`.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass and is submitted with frame `fi`, whose fence was
    /// waited on and whose pictures are settled. `staging` holds `copies`, made from `steps`.
    pub(in crate::vulkan) unsafe fn apply_pictures(
        &mut self,
        (fi, cmd): (usize, vk::CommandBuffer),
        staging: vk::Buffer,
        steps: &[TextureUpload],
        copies: &PictureCopies<'_>,
    ) -> Result<(), RenderError> {
        let mut ops = picture_ops!(self, cmd, staging);
        let warnings = &mut self.warnings;
        // SAFETY: this function's contract.
        unsafe {
            self.pictures
                .apply(&mut ops, fi, steps, copies, &mut |kind| warnings.note(kind))
        }
    }

    /// [`PictureSlots::note_planned`](super::PictureSlots::note_planned) for the app's own frame.
    pub(in crate::vulkan) fn note_planned_pictures(&mut self, planned: PlannedFrame) {
        if let Some(kind) = self.pictures.note_planned(planned) {
            self.warn(kind);
        }
    }

    /// [`PictureSlots::texture`](super::PictureSlots::texture).
    pub(in crate::vulkan) fn picture_texture(
        &self,
        slot: crate::backend::TextureSlot,
    ) -> Option<(vk::DescriptorSet, [u32; 2])> {
        self.pictures.texture(slot)
    }

    /// [`PictureSlots::clear_all`](super::PictureSlots::clear_all). Does nothing when the start
    /// failed before the command buffers were made.
    ///
    /// # Safety
    /// The device is idle.
    pub(in crate::vulkan) unsafe fn clear_pictures_now(&mut self) -> Result<(), vk::Result> {
        let Some(cmd) = self.frames.first().map(|f| f.cmd) else {
            return Ok(());
        };
        let mut ops = picture_ops!(self, cmd, vk::Buffer::null());
        // SAFETY: the device is idle (caller), so frame 0's command buffer is not pending.
        unsafe { self.pictures.clear_all(&mut ops) }
    }

    /// [`PictureSlots::purge`](super::PictureSlots::purge).
    ///
    /// # Safety
    /// The device is idle.
    pub(in crate::vulkan) unsafe fn purge_pictures(&mut self) -> Result<(), vk::Result> {
        let Some(cmd) = self.frames.first().map(|f| f.cmd) else {
            return Ok(());
        };
        let mut ops = picture_ops!(self, cmd, vk::Buffer::null());
        // SAFETY: the device is idle (caller), so frame 0's command buffer is not pending.
        unsafe { self.pictures.purge(&mut ops, &mut self.flow.pending) }
    }

    /// Destroys every picture texture and the descriptor pool. Clear them first
    /// ([`Self::clear_pictures_now`]), unless the device is lost.
    ///
    /// # Safety
    /// The device is idle or lost.
    pub(in crate::vulkan) unsafe fn destroy_pictures(&mut self) {
        let mut ops = picture_ops!(self, vk::CommandBuffer::null(), vk::Buffer::null());
        // SAFETY: this function's contract.
        unsafe { self.pictures.destroy_all(&mut ops) };
        let pool = self.pictures.take_pool();
        // SAFETY: no set of the pool is in use. A null pool is ignored.
        unsafe { self.gpu.device.destroy_descriptor_pool(pool, None) };
    }
}
