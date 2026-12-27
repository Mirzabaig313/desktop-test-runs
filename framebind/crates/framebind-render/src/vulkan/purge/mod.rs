//! The renderer purge ([`Backend::purge`](crate::backend::Backend::purge)): presents the kept
//! last scene again with the uploads that wait, waits for the GPU, wipes the instance ring and
//! the staging bytes, then wipes the kept scenes. And the clear of a glyph atlas before its
//! memory goes back to the driver.
//!
//! What holds what was shown, and what clears it:
//!
//! - The kept last scene and the spare: [`Scene::wipe`](crate::scene::Scene::wipe), by the purge
//!   and by the backend's drop; a spare the render thread did not take is wiped when the next draw
//!   replaces it.
//! - The instance ring (each glyph's position and atlas rectangle): wiped whole by the purge
//!   once the device is idle, and by [`HostBuffer::destroy`] in the drop.
//! - Staging (glyph pixels of the last uploads): the purge wipes each slot's last upload once
//!   the device is idle; `Staging::stage`, `recreate_swapchain` and the drop wipe it too
//!   (D-SEC-08).
//! - The drop wipes the ring and staging only after an idle wait that returned `Ok` or
//!   `ERROR_DEVICE_LOST`; after any other result a submission may still read them, and the
//!   drop leaks them, mapped and not wiped. When the idle wait succeeded and a present fence
//!   did not signal in time (`PresentFences::wait_for_all`), or the atlas clear's own idle wait
//!   failed other than by a lost device (`drop_steps`), the drop leaks the objects but wipes
//!   both first (after a successful idle wait it clears the glyph atlases before that): the
//!   device is idle, so no submission reads them.
//! - Uploads not drawn so far (`FrameLoop::pending`): the purge's first frame applies them.
//!   Queuing an atlas clear drops and wipes every region queued before it
//!   ([`TextureUpload`]'s `Drop`). When the purge draws no frame (no kept scene, no swapchain,
//!   a skipped first frame), the regions queued after the last clear of their atlas, and every
//!   region of an atlas with no clear queued, stay queued with their bytes until the next draw
//!   records them or the drop wipes them: the CPU atlas counts them as uploaded, and the next
//!   frame samples them, so wiping them would draw missing glyphs.
//! - The GPU atlases: cleared by the atlas clear that travels as an upload (the purge clears
//!   none that no such upload asks for, so a clear can never land after glyphs uploaded later),
//!   and by [`clear_now`] before an atlas is freed. A purge that presents nothing
//!   ([`Purge::off_screen`](crate::backend::Purge::off_screen)) runs the clear that waits in a
//!   submission of its own (`PurgeOps::clear_waiting_atlases`): the glyphs uploaded after it are
//!   still queued behind it, and the next draw runs the clear again and then them.
//! - The picture textures: a release clears its texture in its frame and frees it after that
//!   frame's fence; the purge's picture step (`PurgeOps::free_released_pictures`), once the idle
//!   wait succeeded, clears again the textures that wait for a fence (their frame may never have
//!   been submitted) and those whose release is still queued because no frame of the purge drew
//!   it, then frees them (`PictureSlots::purge`). A live picture the core did not release keeps its texture, as a
//!   glyph the CPU atlas counts as uploaded keeps its place. The drop clears every texture with the
//!   atlases, then frees it.
//! - The images of the glass pass (`glass/kept.rs`), which hold what lay under each glass surface: zeroed
//!   and freed by the purge in a step of its own (`PurgeOps::free_glass_images`), once the device is idle
//!   and the pictures are done, and by the drop after the atlases and the pictures. When either submission
//!   fails, other than by a lost device, nothing after it submits or frees: the purge returns the error,
//!   and the drop leaks every object, the images with their pixels, in memory the process keeps.
//! - The damage hashes and extents of partial redraw (geometry and colours, never pixels), when
//!   that path is on: wiped by [`PurgeOps::forget_damage`] before the presents, so that no
//!   purge present keeps pixels an image held before the purge (a region would leave the pixels
//!   outside it), and again after the wipes, so the masked frame's own hashes go too.
//! - Swapchain images: the app cannot clear them. The purge's presents put the kept frame
//!   (the masked screen) into the images the presentation engine hands back, at most
//!   [`MAX_PURGE_PRESENTS`](crate::backend::MAX_PURGE_PRESENTS) of them.
//!
//! The order is [`run_purge`](crate::purge::run_purge), pure logic over [`PurgeOps`], tested
//! with a fake. The two wipe steps are functions over the real pieces
//! ([`wipe_ring_and_staging`], [`Kept::wipe_scenes`](crate::purge::Kept::wipe_scenes)), tested
//! over plain memory; the Vulkan calls of the other steps run only on a device.

use ash::vk;

use super::atlas_texture::AtlasTexture;
use super::device::{Gpu, HostBuffer};
use super::staging::wipe_used_in_all;
use super::{VulkanBackend, vk_err};
use crate::backend::{Atlas, RenderError, TextureUpload};
use crate::purge::PurgeOps;
use crate::staging::Staging;
use crate::upload_plan::plan_uploads;

/// Zeroes the whole of `ring`'s mapping, then each slot's last upload
/// ([`wipe_used_in_all`]).
///
/// # Safety
/// No submission reads `ring` or a slot.
unsafe fn wipe_ring_and_staging<'a>(
    ring: &mut HostBuffer,
    slots: impl Iterator<Item = &'a mut Staging<HostBuffer>>,
) {
    // SAFETY: no submission reads the ring (this function's contract), which is `wipe_front`'s duty; it writes through `&mut`, so nothing on the CPU reads the
    // ring meanwhile.
    unsafe { ring.wipe_front(ring.size) };
    // SAFETY: the GPU is done with every slot (this function's contract), which is
    // `wipe_used_in_all`'s duty.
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
        // SAFETY: the device lives as long as the backend, and `&mut self` makes this thread
        // the only one using its queue, as `vkDeviceWaitIdle` requires.
        unsafe { self.gpu.device.device_wait_idle() }.map_err(vk_err)
    }

    /// The purge's picture step (`PictureSlots::purge`): its clear is a submission of its own
    /// that ends with another idle wait. Only `run_purge` reaches it; the backend's drop clears
    /// and frees the textures itself.
    unsafe fn free_released_pictures(&mut self) -> Result<(), RenderError> {
        // SAFETY: the device is idle (this method's contract).
        unsafe { self.purge_pictures() }.map_err(vk_err)
    }

    /// The purge's glass step (`GlassPass::release_now`): a submission of its own that ends with another
    /// idle wait. Only `run_purge` reaches it; the drop's clear releases the images itself.
    unsafe fn free_glass_images(&mut self) -> Result<(), RenderError> {
        // SAFETY: the device is idle (this method's contract).
        unsafe { self.release_glass_now() }.map_err(vk_err)
    }

    unsafe fn wipe_ring_and_staging(&mut self) {
        // SAFETY: the device is idle (this method's contract), which is the method's duty.
        unsafe { self.wipe_mappings() };
    }

    unsafe fn clear_waiting_atlases(&mut self) -> Result<(), RenderError> {
        // SAFETY: the device is idle (this method's contract), which is the clear's duty.
        unsafe { self.clear_queued_atlases() }.map_err(vk_err)
    }

    unsafe fn clear_lab_images(&mut self) {
        // The lab's rotation images hold the frames the purge presented: cleared too, and the
        // next frame, which is full damage, redraws them from nothing.
        // SAFETY: the device is idle (this method's contract), which is the clear's duty.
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
    /// Wipes the instance ring and every staging slot, and submits nothing: the drop calls it after a clear
    /// that failed, whose command buffer the device may still work on.
    ///
    /// # Safety
    /// No submission reads the ring or a slot; one that clears images may still run.
    pub(super) unsafe fn wipe_mappings(&mut self) {
        let slots = self.frames.iter_mut().map(|f| &mut f.staging);
        // SAFETY: this function's contract, which is the function's duty.
        unsafe { wipe_ring_and_staging(&mut self.ring_buffer, slots) };
    }

    /// Clears both glyph atlases to zero on the GPU and waits for it, before they are freed, the
    /// lab's rotation images (`identity=partial`) the same way, every picture texture, live
    /// and deferred, and the images of the glass pass, which this frees. Nothing when no atlas holds
    /// pixels and no rotation image holds a frame, or there is no command buffer (the backend's
    /// set-up failed before it made them).
    ///
    /// # Safety
    /// The device is idle: no submission is pending.
    pub(super) unsafe fn clear_atlases_now(&mut self) -> Result<(), vk::Result> {
        let Some(cmd) = self.frames.first().map(|f| f.cmd) else {
            return Ok(());
        };
        let textures = [self.atlas.as_ref(), self.color_atlas.as_ref()];
        // SAFETY: the device is idle (this function's contract), so `cmd` is not pending; it
        // is one of this backend's command buffers, allocated in `init` from `command_pool`,
        // which `init` creates with `RESET_COMMAND_BUFFER`, so it may be reset.
        // An error ends the clears here and below: the GPU may still work on the command buffer, which the
        // next one would reset, and the drop leaks what it cannot clear.
        unsafe { clear_now(&self.gpu, cmd, textures.into_iter().flatten()) }?;
        // SAFETY: the clear above returned `Ok`, which ends with the device idle.
        unsafe { self.clear_check_images_now() }?;
        // SAFETY: as above, and so did the check's.
        unsafe { self.clear_pictures_now() }?;
        // SAFETY: as above, and so did the pictures'.
        unsafe { self.release_glass_now() }
    }

    /// Zeroes on the GPU each atlas with pixels whose clear waits among the uploads not drawn so
    /// far, and waits for it. Each stays ready to be sampled, and its queued steps stay queued.
    /// Nothing without a command buffer (the start failed before it made them).
    ///
    /// # Safety
    /// The device is idle: no submission is pending.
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
        // SAFETY: the device is idle (this function's contract), so `cmd` is not pending and
        // nothing uses the textures; `init` allocated `cmd` from a pool that allows its reset. A
        // plan of a clear alone has no region, so no staging buffer is read, and every texture that
        // holds pixels is in the layout its uploads leave.
        unsafe {
            submit_and_wait(&self.gpu, cmd, |cmd| {
                for (atlas, texture) in &mut cleared {
                    let plan = plan_uploads(&steps, *atlas, Some(texture.side), max_side, 0);
                    texture.record_uploads(d, cmd, vk::Buffer::null(), &plan);
                }
            })
        }
    }

    /// Zeroes every image of the glass pass on the GPU, waits for it and frees them. Nothing when the pass
    /// holds none.
    ///
    /// # Safety
    /// The device is idle: no submission is pending.
    unsafe fn release_glass_now(&mut self) -> Result<(), vk::Result> {
        let Some(cmd) = self.frames.first().map(|f| f.cmd) else {
            return Ok(());
        };
        // SAFETY: the device is idle (this function's contract), so `cmd` is not pending; `init` allocated it
        // from a pool that allows its reset.
        unsafe { self.glass.release_now(&self.gpu, cmd) }
    }
}

/// Whether any of `textures` holds pixels an upload put there, so a clear is worth a
/// submission.
fn any_holds_pixels<'a>(mut textures: impl Iterator<Item = &'a AtlasTexture>) -> bool {
    textures.any(AtlasTexture::holds_pixels)
}

/// Clears each of `textures` that holds pixels to zero on the GPU with `cmd`, submits, and
/// waits for the device to go idle again, so the textures can be destroyed with no glyph
/// pixels in their memory (the driver may hand freed memory to anyone). Records and submits
/// nothing when none holds pixels ([`AtlasTexture::record_wipe`]).
///
/// # Safety
/// The device is idle, so `cmd` is not pending and nothing reads the textures; `cmd` was
/// allocated from a pool created with `RESET_COMMAND_BUFFER`.
pub(super) unsafe fn clear_now<'a>(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    textures: impl Iterator<Item = &'a AtlasTexture> + Clone,
) -> Result<(), vk::Result> {
    if !any_holds_pixels(textures.clone()) {
        return Ok(());
    }
    let d = &gpu.device;
    // SAFETY: the device is idle and `cmd`'s pool allows a reset (caller), so nothing else uses
    // the textures, and `record_wipe` records into `cmd` outside a render pass.
    unsafe {
        submit_and_wait(gpu, cmd, |cmd| {
            for texture in textures {
                texture.record_wipe(d, cmd);
            }
        })
    }
}

/// Resets `cmd`, lets `record` record into it outside any render pass, submits it and waits for
/// the device to go idle: a one-off submission for the clears that come before a free.
///
/// # Safety
/// The device is idle, so `cmd` is not pending; `cmd` was allocated from a pool created with
/// `RESET_COMMAND_BUFFER`; what `record` records is valid in a command buffer with no render
/// pass begun.
pub(super) unsafe fn submit_and_wait(
    gpu: &Gpu,
    cmd: vk::CommandBuffer,
    record: impl FnOnce(vk::CommandBuffer),
) -> Result<(), vk::Result> {
    let d = &gpu.device;
    #[cfg(all(test, target_os = "linux"))]
    super::headless::note_one_off();
    // SAFETY (whole body): the device is idle and `cmd`'s pool allows a reset (caller), so `cmd`
    // may be reset and recorded; the queue is used only by this thread (every caller holds the
    // backend mutably); the wait at the end makes the work finish before the caller frees what
    // it touched.
    unsafe {
        d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        d.begin_command_buffer(cmd, &begin)?;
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
