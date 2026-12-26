//! The backend's side of the picture slots: where [`VulkanBackend`] queues, applies, settles,
//! purges, clears and frees them. Each method lends the slots the device pieces it needs
//! ([`VulkanPictureOps`]). They run only on a device.

use ash::vk;

use super::super::VulkanBackend;
use super::PictureCopies;
use super::gpu::{VulkanPictureOps, create_picture_pool};
use crate::backend::{RenderError, TextureUpload};
use crate::draw_plan::PlannedFrame;

/// The device pieces of `backend` the slots use, borrowed field by field so the slots stay free
/// to borrow mutably.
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
    /// Queues `uploads` after the ones not drawn so far: the picture plan checks the picture steps
    /// (counting each refused step's warning), then the atlases' steps are trimmed as before.
    pub(in crate::vulkan) fn queue_frame_uploads(&mut self, uploads: Vec<TextureUpload>) {
        let warnings = &mut self.warnings;
        let max_side = self.gpu.limits.max_image_dimension2_d;
        self.pictures
            .queue_with_atlases(&mut self.flow.pending, uploads, max_side, &mut |kind| {
                warnings.note(kind)
            });
    }

    /// Makes the picture pool and its sets, once, after the pipelines.
    ///
    /// # Safety
    /// `init` made the device and the pipelines.
    pub(in crate::vulkan) unsafe fn start_pictures(&mut self) -> Result<(), RenderError> {
        // SAFETY: the device made the pipelines (caller).
        let (pool, sets) = unsafe { create_picture_pool(&self.gpu.device, &self.pipelines) }?;
        self.pictures.give_sets(pool, &sets);
        Ok(())
    }

    /// Destroys the picture textures whose clear frame `frame` recorded.
    ///
    /// # Safety
    /// Frame `frame`'s fence signalled after its last submission.
    pub(in crate::vulkan) unsafe fn settle_pictures(&mut self, frame: usize) {
        let mut ops = picture_ops!(self, vk::CommandBuffer::null(), vk::Buffer::null());
        // SAFETY: the caller's duty.
        unsafe { self.pictures.settle(&mut ops, frame) };
    }

    /// Applies the frame's picture steps, recording into `cmd` before whatever samples a slot.
    ///
    /// # Safety
    /// As [`super::PictureSlots::apply`]: `cmd` is frame `fi`'s or goes to the queue before it in the same
    /// submission, recording outside a render pass, the frame's fence was waited on and its pictures settled, and `staging` holds
    /// `copies`, made from `steps`.
    pub(in crate::vulkan) unsafe fn apply_pictures(
        &mut self,
        (fi, cmd): (usize, vk::CommandBuffer),
        staging: vk::Buffer,
        steps: &[TextureUpload],
        copies: &PictureCopies<'_>,
    ) -> Result<(), RenderError> {
        let mut ops = picture_ops!(self, cmd, staging);
        let warnings = &mut self.warnings;
        // SAFETY: the caller's duty.
        unsafe {
            self.pictures
                .apply(&mut ops, fi, steps, copies, &mut |kind| warnings.note(kind))
        }
    }

    /// What the app frame's draw plan found ([`super::PictureSlots::note_planned`]): one
    /// `PictureMissing` for a frame that drew a picture of a slot never created or whose create
    /// failed, whose slots are marked failed.
    pub(in crate::vulkan) fn note_planned_pictures(&mut self, planned: PlannedFrame) {
        if let Some(kind) = self.pictures.note_planned(planned) {
            self.warn(kind);
        }
    }

    /// The descriptor set and the size of `slot`'s texture, for a draw's texture step.
    pub(in crate::vulkan) fn picture_texture(
        &self,
        slot: crate::backend::TextureSlot,
    ) -> Option<(vk::DescriptorSet, [u32; 2])> {
        self.pictures.texture(slot)
    }

    /// Clears every picture texture, live and deferred, on the GPU and waits for it: the drop's
    /// clear. Nothing without a command buffer (the start failed before it made them).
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

    /// The purge's picture step ([`super::PictureSlots::purge`]).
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

    /// Destroys every picture texture, live and deferred, with no clear (the drop cleared them
    /// first, or the device is lost), and the picture pool.
    ///
    /// # Safety
    /// The device is idle or lost.
    pub(in crate::vulkan) unsafe fn destroy_pictures(&mut self) {
        let mut ops = picture_ops!(self, vk::CommandBuffer::null(), vk::Buffer::null());
        // SAFETY: the device is idle or lost (caller).
        unsafe { self.pictures.destroy_all(&mut ops) };
        let pool = self.pictures.take_pool();
        // SAFETY: the device is idle or lost, so no set of the pool is in use; a null pool is
        // ignored.
        unsafe { self.gpu.device.destroy_descriptor_pool(pool, None) };
    }
}
