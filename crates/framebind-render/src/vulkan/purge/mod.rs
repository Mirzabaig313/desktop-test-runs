//! Wipes what the backend holds of the screen's content: the Vulkan side of
//! [`Backend::purge`](crate::backend::Backend::purge), and the clear of a texture before its memory
//! goes back to the driver.
//!
//! [`run_purge`](crate::purge::run_purge) has the order of the steps. What stays after a purge:
//!
//! - Uploads that no frame has recorded yet. The CPU atlas counts them as uploaded, so wiping them
//!   would lose glyphs. The next draw records them, or the drop wipes them.
//! - Pictures the app did not release, and glyphs whose atlas was not cleared.
//! - The swapchain images, which an app cannot clear. The purge presents the kept (masked) frame
//!   into up to [`MAX_PURGE_PRESENTS`](crate::backend::MAX_PURGE_PRESENTS) of them.
//!
//! When the GPU may still use an object, the backend's drop leaks it with its content
//! (`drop_steps`).

use ash::vk;

use super::atlas_texture::AtlasTexture;
use super::device::{Gpu, HostBuffer};
use super::staging::wipe_used_in_all;
use super::{VulkanBackend, restart_commands, vk_err};
use crate::backend::{Atlas, RenderError, TextureUpload};
use crate::purge::PurgeOps;
use crate::staging::Staging;
use crate::upload_plan::plan_uploads;

/// # Safety
/// No submission reads `ring` or a slot.
unsafe fn wipe_ring_and_staging<'a>(
    ring: &mut HostBuffer,
    slots: impl Iterator<Item = &'a mut Staging<HostBuffer>>,
) {
    // SAFETY: this function's contract.
    unsafe { ring.wipe_front(ring.size) };
    // SAFETY: this function's contract.
    unsafe { wipe_used_in_all(slots) };
}

impl PurgeOps for VulkanBackend {
    fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool {
        self.queue_frame_uploads(uploads);
        !self.flow.pending.is_empty()
    }

    fn image_count(&self) -> u32 {
        self.swapchain.as_ref().map_or(0, |sc| {
            u32::try_from(sc.framebuffers.len()).unwrap_or(u32::MAX)
        })
    }

    fn has_last_scene(&self) -> bool {
        self.kept.last.is_some()
    }

    fn present_last(&mut self) -> Result<bool, RenderError> {
        let before = self.flow.presented();
        self.run_on_last(|flow, ops| flow.draw(ops))?;
        Ok(self.flow.presented() != before)
    }

    fn wait_idle(&mut self) -> Result<(), RenderError> {
        // SAFETY: the device lives as long as the backend, and only this thread uses its queue.
        unsafe { self.gpu.device.device_wait_idle() }.map_err(vk_err)
    }

    unsafe fn free_released_pictures(&mut self) -> Result<(), RenderError> {
        // SAFETY: the device is idle (this method's contract).
        unsafe { self.purge_pictures() }.map_err(vk_err)
    }

    unsafe fn free_glass_images(&mut self) -> Result<(), RenderError> {
        // SAFETY: the device is idle (this method's contract).
        unsafe { self.release_glass_now() }.map_err(vk_err)
    }

    unsafe fn wipe_ring_and_staging(&mut self) {
        // SAFETY: the device is idle (this method's contract).
        unsafe { self.wipe_mappings() };
    }

    unsafe fn clear_waiting_atlases(&mut self) -> Result<(), RenderError> {
        // SAFETY: the device is idle (this method's contract).
        unsafe { self.clear_queued_atlases() }.map_err(vk_err)
    }

    unsafe fn clear_lab_images(&mut self) {
        // They hold the frames the purge presented.
        // SAFETY: the device is idle (this method's contract).
        if unsafe { self.clear_check_images_now() }.is_err() {
            self.end_check_after_failed_clear();
        }
    }

    fn wipe_scenes(&mut self, keep_last: bool) {
        self.kept.wipe_scenes(keep_last);
    }

    fn forget_damage(&mut self) {
        self.forget_partial();
    }
}

impl VulkanBackend {
    /// Wipes the ring and every staging buffer. It submits nothing, so the drop can call it after a
    /// failed clear.
    ///
    /// # Safety
    /// No submission reads the ring or a staging buffer.
    pub(super) unsafe fn wipe_mappings(&mut self) {
        let slots = self.frames.iter_mut().map(|f| &mut f.staging);
        // SAFETY: this function's contract.
        unsafe { wipe_ring_and_staging(&mut self.ring_buffer, slots) };
    }

    /// Clears the atlases, the lab's rotation images and the picture textures, then clears and
    /// frees the glass images. Does nothing when the start failed before the command buffers were
    /// made.
    ///
    /// # Safety
    /// The device is idle.
    pub(super) unsafe fn clear_atlases_now(&mut self) -> Result<(), vk::Result> {
        let Some(cmd) = self.frames.first().map(|f| f.cmd) else {
            return Ok(());
        };
        let textures = [self.atlas.as_ref(), self.color_atlas.as_ref()];
        // SAFETY: the device is idle (caller), so `cmd` is not pending, and its pool has
        // `RESET_COMMAND_BUFFER`. An error ends the clears, since the next one would reset a
        // command buffer the GPU may still use.
        unsafe { clear_now(&self.gpu, cmd, textures.into_iter().flatten()) }?;
        // SAFETY: the clear above left the device idle.
        unsafe { self.clear_check_images_now() }?;
        // SAFETY: as above.
        unsafe { self.clear_pictures_now() }?;
        // SAFETY: as above.
        unsafe { self.release_glass_now() }
    }

    /// Clears each atlas whose clear is still queued. The uploads stay queued: the next draw clears
    /// again and then records them.
    ///
    /// # Safety
    /// The device is idle.
    unsafe fn clear_queued_atlases(&mut self) -> Result<(), vk::Result> {
        let Some(cmd) = self.frames.first().map(|f| f.cmd) else {
            return Ok(());
        };
        let steps = [TextureUpload::Clear, TextureUpload::ColorClear];
        let queued = |clear: &TextureUpload| {
            let same = std::mem::discriminant(clear);
            let mut waiting = self.flow.pending.iter();
            waiting.any(|upload| std::mem::discriminant(upload) == same)
        };
        let waits = [queued(&steps[0]), queued(&steps[1])];
        let max_side = self.gpu.limits.max_image_dimension2_d;
        let atlases = [
            (Atlas::Grey, self.atlas.as_mut()),
            (Atlas::Color, self.color_atlas.as_mut()),
        ];
        let mut cleared: Vec<_> = atlases
            .into_iter()
            .zip(waits)
            .filter(|(_, waits)| *waits)
            .filter_map(|((atlas, texture), _)| Some((atlas, texture?)))
            .filter(|(_, texture)| texture.holds_pixels())
            .collect();
        if cleared.is_empty() {
            return Ok(());
        }
        let d = &self.gpu.device;
        // SAFETY: the device is idle (caller), so `cmd` is not pending, and its pool has
        // `RESET_COMMAND_BUFFER`. A plan with only a clear reads no staging buffer.
        unsafe {
            submit_and_wait(&self.gpu, cmd, |cmd| {
                for (atlas, texture) in &mut cleared {
                    let plan = plan_uploads(&steps, *atlas, Some(texture.side), max_side, 0);
                    texture.record_uploads(d, cmd, vk::Buffer::null(), &plan);
                }
            })
        }
    }

    /// Clears and frees every image of the glass pass.
    ///
    /// # Safety
    /// The device is idle.
    unsafe fn release_glass_now(&mut self) -> Result<(), vk::Result> {
        let Some(cmd) = self.frames.first().map(|f| f.cmd) else {
            return Ok(());
        };
        // SAFETY: the device is idle (caller), so `cmd` is not pending, and its pool has
        // `RESET_COMMAND_BUFFER`.
        unsafe { self.glass.release_now(&self.gpu, cmd) }
    }
}

fn any_holds_pixels<'a>(mut textures: impl Iterator<Item = &'a AtlasTexture>) -> bool {
    textures.any(AtlasTexture::holds_pixels)
}

/// Clears each of `textures` that holds pixels and waits until the device is idle. Do this before
/// freeing one: the driver may hand its memory to anyone.
///
/// # Safety
/// The device is idle, and the pool of `cmd` has `RESET_COMMAND_BUFFER`.
pub(super) unsafe fn clear_now<'a>(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    textures: impl Iterator<Item = &'a AtlasTexture> + Clone,
) -> Result<(), vk::Result> {
    if !any_holds_pixels(textures.clone()) {
        return Ok(());
    }
    let d = &gpu.device;
    // SAFETY: the device is idle and the pool allows a reset (caller).
    unsafe {
        submit_and_wait(gpu, cmd, |cmd| {
            for texture in textures {
                texture.record_wipe(d, cmd);
            }
        })
    }
}

/// Submits what `record` records into `cmd` and waits until the device is idle.
///
/// # Safety
/// The device is idle, the pool of `cmd` has `RESET_COMMAND_BUFFER`, and what `record` records is
/// valid outside a render pass.
pub(super) unsafe fn submit_and_wait(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    record: impl FnOnce(vk::CommandBuffer),
) -> Result<(), vk::Result> {
    let d = &gpu.device;
    #[cfg(all(test, target_os = "linux"))]
    super::headless::note_one_off();
    // SAFETY: `cmd` is not pending and may be reset (caller). Only this thread uses the queue.
    unsafe {
        restart_commands(d, cmd)?;
        record(cmd);
        d.end_command_buffer(cmd)?;
        let cmds = [cmd];
        let submit = vk::SubmitInfo::default().command_buffers(&cmds);
        d.queue_submit(gpu.queue, &[submit], vk::Fence::null())?;
        #[cfg(all(test, target_os = "linux"))]
        if super::headless::wait_fails() {
            return Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY);
        }
        d.device_wait_idle()
    }
}

#[cfg(test)]
mod tests;
