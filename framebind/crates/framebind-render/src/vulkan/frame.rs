//! One frame of [`VulkanBackend`]: the Vulkan calls behind [`FrameOps`], and recording the command
//! buffer.

use std::time::Instant;

use ash::vk;

use super::atlas_texture::{AtlasTexture, ensure_staging};
use super::depth::begin_depth_pass;
use super::flow::FrameOps;
use super::glass::{BackdropSource, MainPass};
use super::lab::CheckFrame;
use super::occlusion::{Closing, PassBMarks, PassBQuery, eligible_for_sample, pass_b_drawn_px};
use super::partial::{
    PassCommands, PassHandles, PassRequest, PassTarget, begin_pass_with_state, choose_pass,
};
use super::pictures::{PictureCopies, picture_copies, stage_frame, texture_push};
#[cfg(any(test, feature = "lab"))]
use super::present_region::PresentRegion;
use super::present_time::chain_present_time;
use super::purge::clear_now;
use super::{VulkanBackend, WAIT_TIMEOUT_NS, restart_commands, vk_err};
use crate::backend::{Atlas, FrameStats, RenderError, TextureUpload, WARN_RING_OVERFLOW};
use crate::color::Rgba;
use crate::damage::{FrameFacts, atlas_uploaded};
use crate::draw_plan::PictureTextures;
use crate::draw_plan::{
    BindLayout, DrawPlan, FrameLayout, PackRequest, PackedFrame, PackingAsk, PipelineRef,
    PlannedFrame, SEQUENCE_BASE_OFFSET, Step, choose_packing, opaque_path_ready, pack_frame,
    plan_draws,
};
use crate::frame::AtlasUse;
use crate::geometry::Size;
use crate::pack::ARRAYS;
use crate::pack::opaque::{
    FrameOrdering, WARN_DEPTH_SEQUENCE_FULL, WARN_OPAQUE_SPLIT_SKIPPED, frame_ordering,
};
use crate::pipelines::{PipelineSet, RenderPassUse};
use crate::scene::{Kind, Scene, kind_index};
use crate::upload_plan::{UploadPlan, plan_uploads};

impl AtlasUse {
    /// The atlases that exist. The frame uploads into them before its render pass, so a new one can
    /// be sampled by then.
    pub(super) fn existing(backend: &VulkanBackend) -> Self {
        Self {
            grey: backend.atlas.is_some(),
            color: backend.color_atlas.is_some(),
        }
    }

    /// The atlases with pixels from an earlier submission. A pass that runs before the frame's own
    /// commands may sample only these.
    #[cfg(any(test, feature = "lab"))]
    pub(super) fn holding_pixels(backend: &VulkanBackend) -> Self {
        let holds =
            |atlas: &Option<AtlasTexture>| atlas.as_ref().is_some_and(AtlasTexture::holds_pixels);
        Self {
            grey: holds(&backend.atlas),
            color: holds(&backend.color_atlas),
        }
    }
}

/// The push constants for the grey kinds and for colour glyphs. They differ in the side of the
/// atlas.
#[derive(Clone, Copy)]
struct Pushes {
    grey: [f32; 4],
    color: [f32; 4],
}

#[derive(Clone, Copy)]
struct BatchView {
    viewport: vk::Viewport,
    atlases: AtlasUse,
    pipeline_set: PipelineSet,
}

/// What the frame uploads before its render pass.
pub(super) struct FrameUploads<'a> {
    atlases: [&'a UploadPlan<'a>; 2],
    pictures: (&'a [TextureUpload], &'a PictureCopies<'a>),
    staging: vk::Buffer,
}

pub(super) fn full_viewport(extent: vk::Extent2D) -> vk::Viewport {
    vk::Viewport {
        x: 0.0,
        y: 0.0,
        width: extent.width as f32,
        height: extent.height as f32,
        min_depth: 0.0,
        max_depth: 1.0,
    }
}

/// One frame of [`VulkanBackend`].
pub(super) struct Draw<'a> {
    pub backend: &'a mut VulkanBackend,
    pub scene: &'a Scene,
    pub clear: Rgba,
    /// [`Backend::draw_at`](crate::backend::Backend::draw_at). `None` for a redraw and for the
    /// present of a purge or of the retention check.
    pub desired_present_ns: Option<u64>,
}

impl FrameOps for Draw<'_> {
    fn recreate_swapchain(&mut self) -> Result<(), RenderError> {
        self.backend.recreate_swapchain()
    }

    fn swapchain_extent(&self) -> Option<(u32, u32)> {
        self.backend.swapchain_extent()
    }

    fn surface_extent(&mut self) -> Result<(u32, u32), RenderError> {
        let gpu = &self.backend.gpu;
        // SAFETY: `gpu` owns the physical device and the surface.
        let caps = unsafe {
            gpu.surface_fn
                .get_physical_device_surface_capabilities(gpu.physical, gpu.surface)
        }
        .map_err(vk_err)?;
        Ok((caps.current_extent.width, caps.current_extent.height))
    }

    fn wait_fence(&mut self, frame: usize) -> Result<(), vk::Result> {
        let fence = self.backend.frames[frame].in_flight;
        // SAFETY: the fence belongs to this device and outlives the wait.
        unsafe {
            self.backend
                .gpu
                .device
                .wait_for_fences(&[fence], true, WAIT_TIMEOUT_NS)
        }?;
        // SAFETY: the wait returned `Ok`, and `write_instances` has not written the slot again.
        unsafe { self.backend.wipe_stranded_tail(frame) };
        // SAFETY: the frame's last submission, which cleared the picture textures it released, is
        // done.
        unsafe { self.backend.settle_pictures(frame) };
        // SAFETY: as above, for the glass images it released and for the slot's timestamps.
        unsafe {
            let b = &mut *self.backend;
            let gpu_ns = b.glass.settle(&b.gpu.device, frame, &mut b.warnings);
            b.lab_note_glass(gpu_ns);
        }
        Ok(())
    }

    unsafe fn acquire(&mut self, frame: usize) -> Result<(u32, bool), vk::Result> {
        let b = &mut *self.backend;
        // `FrameLoop` acquires only with a swapchain.
        let Some(sc) = &b.swapchain else {
            return Err(vk::Result::ERROR_OUT_OF_DATE_KHR);
        };
        // SAFETY: the swapchain is valid and the semaphore is unsignalled (caller).
        let acquired = unsafe {
            b.gpu.swapchain_fn.acquire_next_image(
                sc.handle,
                WAIT_TIMEOUT_NS,
                b.frames[frame].image_available,
                vk::Fence::null(),
            )
        };
        // `SUBOPTIMAL` hints at a rotated window, whose present passes no region.
        #[cfg(any(test, feature = "lab"))]
        if let (Ok((_, suboptimal)), Some(sc)) = (&acquired, b.swapchain.as_mut()) {
            sc.present_signal.after_acquire(*suboptimal);
        }
        acquired
    }

    unsafe fn submit(
        &mut self,
        frame: usize,
        image: u32,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError> {
        let start = Instant::now();
        let b = &mut *self.backend;
        b.partial_frame_starts(start);
        // The retention check may replace the app's frame by an empty one in a colour of its own.
        let kind = b.retention_begin_frame(image);
        let marker = b.retention_clear_for(kind, self.clear);
        let empty = marker.map(|_| Scene::default());
        let (scene, clear) = match (&empty, marker) {
            (Some(empty), Some(marker)) => (empty, marker),
            _ => (self.scene, self.clear),
        };
        // SAFETY: the handles are valid. The frame's fence was waited on (caller), so its command
        // buffer, ring slice, staging buffer and acquire semaphore are free.
        let offsets = unsafe {
            let offsets = b.record(frame, image, scene, clear, uploads)?;
            let f = &b.frames[frame];
            let sc = b.swapchain.as_ref().ok_or(RenderError::OutOfDate)?;
            let wait = [f.image_available];
            let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
            let cmds = [f.cmd];
            let signal = [sc.render_finished[image as usize]];
            let submit = vk::SubmitInfo::default()
                .wait_semaphores(&wait)
                .wait_dst_stage_mask(&stages)
                .command_buffers(&cmds)
                .signal_semaphores(&signal);
            // The glass work goes first, in a batch that waits for no image. The one fence covers
            // both.
            let glass = b.glass.commands(frame);
            let ahead = [glass.unwrap_or_default()];
            let batches = [vk::SubmitInfo::default().command_buffers(&ahead), submit];
            let batches = &batches[usize::from(glass.is_none())..];
            // Reset right before the submit: an early return after it would leave the next wait
            // hanging.
            b.gpu.device.reset_fences(&[f.in_flight]).map_err(vk_err)?;
            b.gpu
                .device
                .queue_submit(b.gpu.queue, batches, f.in_flight)
                .map_err(vk_err)?;
            b.glass.submitted(frame);
            // The frame's fence covers the retention copy from here on.
            b.retention_submitted();
            // The submission resets and writes the slot's timestamp queries.
            if let Some(timer) = b.timing.as_mut() {
                timer.mark_submitted(frame);
            }
            if let Some(occlusion) = b.occlusion.as_mut() {
                occlusion.mark_submitted(frame);
            }
            offsets
        };
        let elapsed = start.elapsed();
        b.last_render_ns = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        // After the timing, since it waits for the frame's fence.
        // SAFETY: frame `frame` was submitted with its `in_flight` fence.
        unsafe { b.finish_check_frame(frame) };
        if kind.runs_lab_passes() {
            // SAFETY: the frame was submitted with its instances at `offsets`, and nothing was
            // recorded for another frame since.
            unsafe { b.replay_drawn_frame(scene, clear, offsets) };
        }
        Ok(FrameStats {
            record_and_submit_us: u32::try_from(elapsed.as_micros()).unwrap_or(u32::MAX),
            ..FrameStats::default()
        })
    }

    unsafe fn present(&mut self, image: u32) -> Result<bool, vk::Result> {
        let sc = self
            .backend
            .swapchain
            .as_ref()
            .ok_or(vk::Result::ERROR_OUT_OF_DATE_KHR)?;
        let wait = [sc.render_finished[image as usize]];
        let swapchains = [sc.handle];
        let fence = self.backend.take_present_fence();
        let fences = [fence.unwrap_or_default()];
        let mut fence_info = vk::SwapchainPresentFenceInfoEXT::default().fences(&fences);
        // The region that changed, for an incremental present.
        #[cfg(any(test, feature = "lab"))]
        let region = self.backend.present_region();
        #[cfg(any(test, feature = "lab"))]
        let regions = [vk::PresentRegionKHR::default()
            .rectangles(region.as_ref().map_or(&[][..], PresentRegion::rects))];
        #[cfg(any(test, feature = "lab"))]
        let mut regions_info = vk::PresentRegionsKHR::default().regions(&regions);
        // The wanted time. After a present that had one, the next present resets the window's time.
        let plan = self.backend.next_present_time(self.desired_present_ns);
        let times = [plan.time.unwrap_or_default()];
        let mut times_info = vk::PresentTimesInfoGOOGLE::default().times(&times);
        let indices = [image];
        let mut present = vk::PresentInfoKHR::default()
            .wait_semaphores(&wait)
            .swapchains(&swapchains)
            .image_indices(&indices);
        if fence.is_some() {
            present = present.push_next(&mut fence_info);
        }
        #[cfg(any(test, feature = "lab"))]
        if region.is_some() {
            present = present.push_next(&mut regions_info);
        }
        present = chain_present_time(present, &mut times_info, &plan);
        let b = &*self.backend;
        // SAFETY: `image` was submitted (caller) and signals `wait`. The fence is unsignalled and
        // belongs to no other present. Everything chained lives to the end of this function and has
        // one entry for the one swapchain.
        //
        // A region is chained only on a device with `VK_KHR_incremental_present` and for a
        // swapchain with the `IDENTITY` pre-transform. Its rectangles are not empty and lie inside
        // the image, in layer 0 (`PresentRegion::of`). A time is chained only on a device with
        // `VK_GOOGLE_display_timing`.
        let presented = unsafe { b.gpu.swapchain_fn.queue_present(b.gpu.queue, &present) };
        // A present that was not queued gives its fence back. An out-of-date one keeps it, since it
        // is unclear whether the fence signals.
        self.backend.note_presented_fence(fence, presented);
        // `SUBOPTIMAL` hints at a rotated window, so the next present passes no region.
        #[cfg(any(test, feature = "lab"))]
        if let Some(sc) = self.backend.swapchain.as_mut() {
            sc.present_signal.after_present(presented);
        }
        if presented.is_ok() {
            self.backend.retention_presented();
        }
        presented
    }

    fn commit_frame(&mut self, image: u32) {
        let b = &mut *self.backend;
        b.glass.frame_drawn();
        b.partial_frame_drawn(image);
    }

    fn fail_frame(&mut self) {
        self.backend.glass.frame_failed();
        self.backend.partial_frame_failed();
    }

    unsafe fn abandon(&mut self, frame: usize, image: u32) {
        // SAFETY: `image` was acquired with the semaphore of frame `frame`, whose submit failed
        // (caller).
        unsafe { self.backend.release_acquired_image(frame, image) };
    }

    fn warn(&mut self, kind: &'static str) {
        self.backend.warn(kind);
    }
}

impl VulkanBackend {
    /// Uploads the atlas changes, writes the instances and records the command buffer of frame
    /// `fi`. Returns where in the ring the instances are.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on, and `image` was acquired.
    unsafe fn record(
        &mut self,
        fi: usize,
        image: u32,
        scene: &Scene,
        clear: Rgba,
        uploads: &[TextureUpload],
    ) -> Result<[(u64, u32); ARRAYS], RenderError> {
        let max_side = self.gpu.limits.max_image_dimension2_d;
        let side = |t: &Option<AtlasTexture>| t.as_ref().map(|a| a.side);
        // Both atlases and the pictures share the frame's staging buffer.
        let grey = plan_uploads(uploads, Atlas::Grey, side(&self.atlas), max_side, 0);
        let color = plan_uploads(
            uploads,
            Atlas::Color,
            side(&self.color_atlas),
            max_side,
            grey.staging_bytes,
        );
        let pictures = picture_copies(uploads, color.staging_bytes);
        for &w in grey.warnings.iter().chain(&color.warnings) {
            self.warn(w);
        }
        // SAFETY: the device is valid. The frame's previous submission has finished (caller), so
        // its staging buffer, ring slice and command buffer are free. Resizing an atlas waits for
        // idle, and no command buffer is recording by then.
        unsafe {
            self.resize_atlases(&grey, &color)?;
            let gpu = &self.gpu;
            // SAFETY: the copies that read the last upload's bytes have finished, so the buffer can
            // be wiped, replaced and written.
            let staging_buffer = stage_frame(
                &mut self.frames[fi].staging,
                [&grey, &color],
                &pictures,
                |slot, bytes, shrink| ensure_staging(gpu, slot, bytes, shrink),
            )?;

            let facts = self.partial_facts(clear, uploads);
            // SAFETY: the device is valid, and no command buffer is recording.
            self.begin_glass(scene, clear, uploads);
            // SAFETY: frame `fi`'s fence was waited on.
            let (offsets, hashed) = self.write_instances(fi, scene, facts);
            self.grow_partial();
            self.route_lines(scene, offsets[kind_index(Kind::Line)].1);
            let query = self.plan_occlusion(scene);
            // SAFETY: as above, and the instances are written and the atlases resized. No command
            // buffer of the frame is recording.
            self.run_lab_passes(fi, scene, clear, offsets);
            let request = PassRequest {
                clear,
                plan: self.pass_plan(image, hashed),
            };
            // SAFETY: frame `fi`'s fence was waited on and `image` was acquired. No command buffer
            // is recording.
            self.begin_check_frame(fi, image);
            let uploads = FrameUploads {
                atlases: [&grey, &color],
                pictures: (uploads, &pictures),
                staging: staging_buffer,
            };
            let (cmd, viewport, draws) = self.begin_frame_commands(fi, image, request, uploads)?;
            let atlases = AtlasUse::existing(self);
            // SAFETY: `cmd` is recording inside the render pass that `begin_frame_commands` began
            // after it reset the occlusion query. The ring slice holds `offsets`, and
            // `frame_layout` names pipelines that exist.
            self.draw_app_frame(cmd, scene, offsets, (viewport, atlases), draws, query);
            let d = &self.gpu.device;
            d.cmd_end_render_pass(cmd);
            #[cfg(all(test, target_os = "linux"))]
            self.record_capture(cmd, image);
            if let Some(timer) = &self.timing {
                // SAFETY: `cmd` is recording outside a render pass, and this slot's reset was
                // recorded into it.
                timer.end_frame(d, cmd, fi);
            }
            let check = CheckFrame {
                scene,
                clear,
                offsets,
                image,
                frame: fi,
                plan: request.plan,
            };
            // SAFETY: `cmd` is recording outside a render pass, after the frame's uploads and its
            // pass. `offsets` are in the ring slice, and the frame's fence was waited on.
            self.record_check_commands(cmd, &check);
            self.gpu.device.end_command_buffer(cmd).map_err(vk_err)?;
            Ok(offsets)
        }
    }

    /// Recreates each atlas whose plan resizes it. The old texture is cleared to zero before it is
    /// freed. When the clear fails, it stays in its slot for the backend's drop.
    ///
    /// # Safety
    /// The device is valid, and no command buffer of this backend is recording.
    unsafe fn resize_atlases(
        &mut self,
        grey: &UploadPlan<'_>,
        color: &UploadPlan<'_>,
    ) -> Result<(), RenderError> {
        // SAFETY: after the wait for idle the old texture is unused and frame 0's command buffer is
        // not pending. Its pool has `RESET_COMMAND_BUFFER` (`init`), which `clear_now` needs.
        unsafe {
            for (atlas, resize) in [(Atlas::Grey, grey.resize), (Atlas::Color, color.resize)] {
                let Some(side) = resize else {
                    continue;
                };
                self.gpu.device.device_wait_idle().map_err(vk_err)?;
                let slot = match atlas {
                    Atlas::Grey => &mut self.atlas,
                    Atlas::Color => &mut self.color_atlas,
                };
                // An error here poisons the frame loop. The host then drops the backend, whose drop
                // clears and frees this atlas.
                clear_now(&self.gpu, self.frames[0].cmd, slot.as_ref().into_iter())
                    .map_err(vk_err)?;
                if let Some(mut old) = slot.take() {
                    old.destroy(&self.gpu.device);
                }
                let texture = AtlasTexture::new(&self.gpu, atlas, side)?;
                self.pipelines
                    .bind_atlas(&self.gpu.device, atlas, texture.image.view);
                *slot = Some(texture);
            }
        }
        Ok(())
    }

    /// Begins frame `fi`'s command buffer, records the uploads and begins the render pass into
    /// `image`. Returns the command buffer, the viewport and whether the batches are to be
    /// recorded, which a pass that only keeps the image's content does not want.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on, and `image` was acquired. A `request` that loads comes
    /// from `pass_plan`, so `image` was presented before and is in `PRESENT_SRC_KHR`.
    unsafe fn begin_frame_commands(
        &mut self,
        fi: usize,
        image: u32,
        request: PassRequest,
        uploads: FrameUploads<'_>,
    ) -> Result<(vk::CommandBuffer, vk::Viewport, bool), RenderError> {
        let FrameUploads {
            atlases: [grey, color],
            pictures: (steps, pictures),
            staging: staging_buffer,
        } = uploads;
        // SAFETY: the device is valid and the frame's previous submission has finished (caller), so
        // its command buffer is free. An atlas with `initialized` set is in
        // `SHADER_READ_ONLY_OPTIMAL` when `cmd` runs, since every upload ends there. An atlas that
        // `record_wipe` cleared is destroyed, or kept by a failed frame, after which nothing is
        // recorded.
        unsafe {
            let d = &self.gpu.device;
            let cmd = self.frames[fi].cmd;
            if self.swapchain.is_none() {
                return Err(RenderError::OutOfDate);
            }
            restart_commands(d, cmd).map_err(vk_err)?;
            if let Some(timer) = self.timing.as_mut() {
                // Before the uploads, so that the GPU time covers them.
                // SAFETY: `cmd` was just begun on the queue family of the timer's clock, and frame
                // `fi`'s fence was waited on.
                timer.start_frame(d, cmd, fi);
            }
            if let Some(occlusion) = self.occlusion.as_mut() {
                // SAFETY: `cmd` was just begun on the graphics queue family, outside a render pass,
                // and frame `fi`'s fence was waited on.
                occlusion.start_frame(d, cmd, fi);
            }
            // The backdrops sample the atlases and the pictures, so a frame that draws one uploads
            // in the buffer that draws it, which runs first.
            // SAFETY: frame `fi`'s fence was waited on.
            let ahead = self.glass.begin_commands(d, fi)?.unwrap_or(cmd);
            if let Some(atlas) = self.atlas.as_mut() {
                atlas.record_uploads(d, ahead, staging_buffer, grey);
            }
            if let Some(atlas) = self.color_atlas.as_mut() {
                atlas.record_uploads(d, ahead, staging_buffer, color);
            }
            // SAFETY: `ahead` is recording outside a render pass and is submitted with frame `fi`,
            // whose pictures are settled (`wait_fence`). `staging_buffer` holds `pictures`, made
            // from `steps`.
            self.apply_pictures((fi, ahead), staging_buffer, steps, pictures)?;
            // SAFETY: `ahead` is recording outside a render pass, after the uploads that leave the
            // atlases and pictures ready to sample. The ring holds the frame's instances.
            self.record_glass(fi, ahead, request.clear)?;
            // SAFETY: `cmd` is recording outside a render pass, the fence of frame `fi` was waited
            // on, and `image` was acquired with the semaphore that the frame's submit waits for.
            self.record_retention_frame(cmd, fi, image);
            // SAFETY: as above, and the uploads and the retention commands are recorded.
            let (viewport, draws) = self.begin_frame_pass(fi, cmd, image, request)?;
            Ok((cmd, viewport, draws))
        }
    }

    /// Begins the render pass of frame `fi`. Returns the viewport and whether the batches are to be
    /// recorded.
    ///
    /// # Safety
    /// `cmd` is frame `fi`'s and is recording outside a render pass, after the uploads and the
    /// retention commands. `image` was acquired with the semaphore that the frame's submit waits
    /// for at `COLOR_ATTACHMENT_OUTPUT`. A `request` that loads comes from `pass_plan`, so `image`
    /// was presented before and is in `PRESENT_SRC_KHR`.
    unsafe fn begin_frame_pass(
        &mut self,
        fi: usize,
        cmd: vk::CommandBuffer,
        image: u32,
        request: PassRequest,
    ) -> Result<(vk::Viewport, bool), RenderError> {
        let d = &self.gpu.device;
        let sc = self.swapchain.as_ref().ok_or(RenderError::OutOfDate)?;
        if self.frame_layout.pass() == RenderPassUse::ColourDepth {
            let framebuffer = sc
                .depth_framebuffer(image)
                .ok_or(RenderError::Unsupported("depth framebuffer"))?;
            // The partial check's pass leaves the colour in `COLOR_ATTACHMENT_OPTIMAL` for its
            // copy.
            let pass = self.check_depth_pass(fi, self.pipelines.depth_pass());
            let clearing = PassCommands::clearing((sc.extent.width, sc.extent.height));
            // SAFETY: the caller's contract. `framebuffer` was made for the depth pass, of the
            // swapchain's extent. `pass` is that pass or the lab's, which is compatible: only the
            // final layout differs.
            let viewport = unsafe {
                begin_depth_pass(d, cmd, (pass, framebuffer), (sc.extent, request.clear))
            };
            self.note_redrawn(&clearing);
            return Ok((viewport, clearing.draws));
        }
        // As for the depth pass above.
        let passes = self.check_pass_handles(
            fi,
            PassHandles {
                #[cfg(any(test, feature = "lab"))]
                hold: self.retention_hold_pass(),
                production: self.pipelines.render_pass,
                #[cfg(any(test, feature = "lab"))]
                load: self.partial_load_pass(),
            },
        );
        let (render_pass, commands) =
            choose_pass(request.plan, (sc.extent.width, sc.extent.height), passes);
        let target = PassTarget {
            render_pass,
            framebuffer: sc.framebuffers[image as usize],
            // Read only for the barrier of a plan that loads, and then the image exists.
            #[cfg(any(test, feature = "lab"))]
            image: sc.image_handle(image).unwrap_or_default(),
        };
        // SAFETY: the caller's contract. A pass that loads comes with its barrier from
        // `PRESENT_SRC_KHR`, and a pass that clears starts from `UNDEFINED`. `PassCommands::of`
        // checked the areas against the framebuffer's extent.
        let viewport = unsafe {
            begin_pass_with_state(d, cmd, &target, &commands, (request.clear, sc.extent))
        };
        // The report's `damage_pixels` counts the app's own frames only.
        if self.retention_frame_kind().runs_lab_passes() {
            self.note_redrawn(&commands);
        }
        Ok((viewport, commands.draws))
    }

    /// Plans the glass of the frame and makes what it lacks. A lab check that draws before the
    /// frame's own commands would sample backdrops that are not there yet, and the retention
    /// check's frames are not the app's. With either, the surfaces draw their fallbacks.
    ///
    /// # Safety
    /// The device is valid, and no command buffer of the frame is recording.
    unsafe fn begin_glass(&mut self, scene: &Scene, clear: Rgba, uploads: &[TextureUpload]) {
        let Some((w, h)) = self.swapchain_extent() else {
            return;
        };
        self.lab_before_glass();
        let held = self.lab_holds_glass();
        let facts = FrameFacts {
            surface: Size { w, h },
            clear,
            atlas_uploaded: atlas_uploaded(uploads),
        };
        let main = MainPass {
            colour_only: self.pipelines.render_pass,
            depth: self.pipelines.depth_pass(),
            atlas_set_layout: self.pipelines.texture_set_layout(),
            pictures: self.pictures.form(),
        };
        let pictures = || self.pictures.stamps_after(uploads);
        // SAFETY: `init` made the device, the passes, the set layout and the command pool, which
        // has `RESET_COMMAND_BUFFER`.
        unsafe {
            self.glass.begin(
                (&self.gpu, self.command_pool, main),
                (scene, facts, pictures),
                (Instant::now(), held),
                &mut self.warnings,
            );
        }
    }

    /// Records the glass work of frame `fi` ([`GlassPass::record`]).
    ///
    /// [`GlassPass::record`]: super::glass::GlassPass::record
    ///
    /// # Safety
    /// `cmd` is the buffer `GlassPass::begin_commands` gave for frame `fi`, or the frame's own when
    /// it gave none. It is recording outside a render pass, after the uploads. Frame `fi`'s fence
    /// was waited on, and its ring slice holds what `write_instances` wrote.
    unsafe fn record_glass(
        &mut self,
        fi: usize,
        cmd: vk::CommandBuffer,
        clear: Rgba,
    ) -> Result<(), RenderError> {
        let side = |atlas: &Option<AtlasTexture>| atlas.as_ref().map(|atlas| atlas.side);
        let source = BackdropSource {
            ring: self.ring_buffer.buffer,
            atlases: [
                side(&self.atlas).map(|side| (self.pipelines.set_for(Atlas::Grey), side)),
                side(&self.color_atlas).map(|side| (self.pipelines.set_for(Atlas::Color), side)),
            ],
            pictures: &self.pictures,
            clear,
        };
        // SAFETY: this function's contract.
        unsafe { self.glass.record(&self.gpu, fi, cmd, &source) }
    }

    /// Plans the occlusion query of the frame: one for a depth frame of the app, once a second.
    fn plan_occlusion(&mut self, scene: &Scene) -> Option<PassBQuery> {
        // Taken out so that the rest of `self` can be read.
        let mut queries = self.occlusion.take()?;
        let app_frame = self.retention_frame_kind().runs_lab_passes();
        let eligible = eligible_for_sample(self.frame_layout, app_frame);
        let surface = self.swapchain.as_ref().map(|sc| Size {
            w: sc.extent.width,
            h: sc.extent.height,
        });
        let query = queries.plan_frame_now(eligible, || {
            surface.map_or(0.0, |surface| pass_b_drawn_px(scene, surface))
        });
        self.occlusion = Some(queries);
        query
    }

    /// Draws the app's own frame, the only one that carries an occlusion query. When nothing is
    /// drawn, the query is begun and ended empty, so that its result becomes available.
    ///
    /// # Safety
    /// As [`VulkanBackend::draw_own_batches_with`], and `query` was reset before the render pass.
    unsafe fn draw_app_frame(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &Scene,
        offsets: [(u64, u32); ARRAYS],
        (viewport, atlases): (vk::Viewport, AtlasUse),
        draws: bool,
        query: Option<PassBQuery>,
    ) {
        if draws && self.retention_frame_kind().draws_scene() {
            let view = BatchView {
                viewport,
                atlases,
                pipeline_set: self.pipeline_set,
            };
            // SAFETY: this function's contract. The ring slice, `frame_layout` and `runs` are what
            // `write_instances` wrote.
            let planned = unsafe { self.draw_own_batches_with(cmd, scene, offsets, view, query) };
            // Here, so that lab passes do not count the missing pictures again.
            self.note_planned_pictures(planned);
        } else if let Some(query) = query {
            // SAFETY: `cmd` is recording inside the render pass, and the query was reset before it
            // and never begun.
            unsafe { Closing::BeginAndEnd(query).record(&self.gpu.device, cmd) };
        }
    }

    /// Draws the frame again for a lab pass, without an occlusion query.
    ///
    /// # Safety
    /// As [`VulkanBackend::draw_batches`], with `offsets`, `frame_layout` and `runs` describing the
    /// frame's ring slice.
    #[cfg(any(test, feature = "lab"))]
    pub(super) unsafe fn draw_own_batches(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &Scene,
        offsets: [(u64, u32); ARRAYS],
        viewport: vk::Viewport,
        atlases: AtlasUse,
        pipeline_set: PipelineSet,
    ) {
        let view = BatchView {
            viewport,
            atlases,
            pipeline_set,
        };
        // SAFETY: this function's contract.
        let _ = unsafe { self.draw_own_batches_with(cmd, scene, offsets, view, None) };
    }

    /// [`VulkanBackend::draw_batches_with`] with the backend's own `frame_layout` and `runs`.
    ///
    /// # Safety
    /// As [`VulkanBackend::draw_batches_with`], with `offsets`, `frame_layout` and `runs`
    /// describing the frame's ring slice.
    unsafe fn draw_own_batches_with(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &Scene,
        offsets: [(u64, u32); ARRAYS],
        view: BatchView,
        query: Option<PassBQuery>,
    ) -> PlannedFrame {
        // Taken out while the rest of `self` is borrowed.
        let runs = std::mem::take(&mut self.runs);
        let packed = PackedFrame {
            offsets,
            layout: self.frame_layout,
            runs: &runs,
        };
        // SAFETY: this function's contract.
        let planned = unsafe { self.draw_batches_with(cmd, scene, packed, view, query) };
        self.runs = runs;
        planned
    }

    /// Records the draws of `scene` as `packed` lays them out ([`plan_draws`]). A glyph batch whose
    /// atlas `atlases` does not allow is skipped. The lines are routed by `line_routes`, which
    /// every packing of a frame shares.
    ///
    /// # Safety
    /// `cmd` is recording inside a render pass compatible with `packed.layout`, and the ring slice
    /// holds what `packed` describes. Each atlas in `atlases` is in `SHADER_READ_ONLY_OPTIMAL` when
    /// `cmd` reaches the draws. The pipelines of `pipeline_set` and of the layout exist.
    #[cfg(any(test, feature = "lab"))]
    pub(super) unsafe fn draw_batches(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &Scene,
        packed: PackedFrame<'_>,
        viewport: vk::Viewport,
        atlases: AtlasUse,
        pipeline_set: PipelineSet,
    ) {
        let view = BatchView {
            viewport,
            atlases,
            pipeline_set,
        };
        // SAFETY: this function's contract.
        let _ = unsafe { self.draw_batches_with(cmd, scene, packed, view, None) };
    }

    /// [`VulkanBackend::draw_batches`] with `query` around pass B. Without a pass B step the query
    /// is begun and ended empty. Returns what the plan found out about the pictures.
    ///
    /// # Safety
    /// As [`VulkanBackend::draw_batches`]. `query` was reset earlier in `cmd`, outside a render
    /// pass, and is not active.
    unsafe fn draw_batches_with(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &Scene,
        packed: PackedFrame<'_>,
        view: BatchView,
        query: Option<PassBQuery>,
    ) -> PlannedFrame {
        let BatchView {
            viewport,
            atlases,
            pipeline_set,
        } = view;
        let push_for = |t: &Option<AtlasTexture>| {
            let side = t.as_ref().map_or(1.0, |a| a.side as f32);
            [viewport.width, viewport.height, side, side]
        };
        let pushes = Pushes {
            grey: push_for(&self.atlas),
            color: push_for(&self.color_atlas),
        };
        // Taken out while the rest of `self` is borrowed.
        let mut batches = std::mem::take(&mut self.batches);
        scene.batches_into(&mut batches);
        let plan = DrawPlan {
            layout: packed.layout,
            set: pipeline_set,
            atlases,
            glass: self.glass.form(),
            counts: packed.offsets.map(|(_, count)| count),
            runs: packed.runs,
            routes: &self.line_routes,
            // A lab pass that runs before the frame's picture steps sees the textures of the frame
            // before.
            textures: PictureTextures {
                pictures: &scene.pictures,
                held: self.pictures.held(),
            },
        };
        let this = &*self;
        let device = &this.gpu.device;
        let mut marks = PassBMarks::new(query);
        let planned = plan_draws(&plan, &batches, &mut |step| {
            if let Some(query) = marks.before(&step) {
                // SAFETY: `cmd` is recording inside the render pass, the query was reset and is not
                // active (caller), and `PassBMarks` gives it once.
                unsafe { query.begin(device, cmd) };
            }
            // SAFETY: this function's contract, and the plan binds a pipeline before it draws or
            // pushes a number for it.
            unsafe { this.carry_out(cmd, step, (packed.offsets, pushes)) };
        });
        // SAFETY: `cmd` is recording inside the render pass, and `marks` knows whether the query
        // was begun.
        unsafe { marks.finish().record(device, cmd) };
        self.batches = batches;
        planned
    }

    /// Carries out one step of a frame's plan.
    ///
    /// # Safety
    /// `cmd` is recording inside a render pass compatible with the step's pipeline, which exists.
    /// The ring slice holds `offsets`. A `Draw` or `GlyphBase` follows the `Bind` it belongs to.
    unsafe fn carry_out(
        &self,
        cmd: vk::CommandBuffer,
        step: Step,
        (offsets, pushes): ([(u64, u32); ARRAYS], Pushes),
    ) {
        let d = &self.gpu.device;
        let p = &self.pipelines;
        match step {
            Step::Bind {
                pipeline:
                    pipeline @ (PipelineRef::Glass { layer } | PipelineRef::GlassPassB { layer }),
                array,
            } => {
                let pass_b = matches!(pipeline, PipelineRef::GlassPassB { .. });
                let Some(draw) = self.glass.surface_draw(usize::from(layer), pass_b) else {
                    debug_assert!(false, "the plan names a glass layer with no target");
                    return;
                };
                #[cfg(all(test, target_os = "linux"))]
                super::headless::note_glass_bind();
                let [w, h, ..] = pushes.grey;
                let push = [w, h, draw.size.w as f32, draw.size.h as f32];
                // SAFETY: `cmd` is recording inside the render pass (caller). The set was made with
                // this layout, over images that are ready to sample.
                unsafe {
                    let set = Some(draw.set);
                    let at = offsets[array].0;
                    self.bind_batch_pipeline(cmd, draw.pipeline, draw.layout, push, set, at);
                }
            }
            Step::GlassBase(base) => {
                // The layout of the whole pass, since any layer may have no target.
                let Some(layout) = self.glass.surface_layout() else {
                    debug_assert!(false, "the plan names glass and the pass made no pipeline");
                    return;
                };
                // SAFETY: a glass pipeline with this layout is bound (caller). The range lies in
                // the layout's one push constant range.
                unsafe {
                    d.cmd_push_constants(
                        cmd,
                        layout,
                        vk::ShaderStageFlags::VERTEX,
                        SEQUENCE_BASE_OFFSET,
                        bytemuck::bytes_of(&base),
                    );
                }
            }
            Step::Bind { pipeline, array } => {
                let handle = p.pipeline_for(pipeline);
                debug_assert!(
                    handle != vk::Pipeline::null(),
                    "{pipeline:?} has no pipeline in the chosen set"
                );
                let binding = pipeline.binding();
                let layout = match binding.layout {
                    BindLayout::Plain => p.plain_layout,
                    BindLayout::Glyph => p.glyph_layout,
                };
                let push = match binding.push {
                    Atlas::Grey => pushes.grey,
                    Atlas::Color => pushes.color,
                };
                let set = binding.set.map(|atlas| match atlas {
                    Atlas::Grey => p.atlas_set,
                    Atlas::Color => p.color_atlas_set,
                });
                // SAFETY: `cmd` is recording inside the render pass (caller).
                unsafe {
                    self.bind_batch_pipeline(cmd, handle, layout, push, set, offsets[array].0);
                }
            }
            Step::GlyphBase(base) => {
                // SAFETY: a grey glyph pipeline is bound (caller), whose layout is `glyph_layout`.
                // The range lies in the layout's one push constant range.
                unsafe {
                    d.cmd_push_constants(
                        cmd,
                        p.glyph_layout,
                        vk::ShaderStageFlags::VERTEX,
                        SEQUENCE_BASE_OFFSET,
                        bytemuck::bytes_of(&base),
                    );
                }
            }
            Step::Draw { first, count } => {
                // SAFETY: the pipeline and the ring array are bound (caller), and `plan_draws`
                // keeps every draw inside the count in `offsets`.
                unsafe { d.cmd_draw(cmd, 4, count, 0, first) };
            }
            Step::Texture(slot) => {
                // The plan names only slots that hold a texture.
                let Some((set, size)) = self.picture_texture(slot) else {
                    debug_assert!(false, "the plan names a slot with no texture");
                    return;
                };
                let push = texture_push([pushes.grey[0], pushes.grey[1]], size);
                // SAFETY: the picture pipeline is bound (caller), whose layout is `glyph_layout`,
                // and the push lies in its one range. `set` has the atlases' layout and names the
                // slot's texture, which lives until after this frame.
                unsafe {
                    d.cmd_push_constants(
                        cmd,
                        p.glyph_layout,
                        vk::ShaderStageFlags::VERTEX,
                        0,
                        bytemuck::bytes_of(&push),
                    );
                    d.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        p.glyph_layout,
                        0,
                        &[set],
                        &[],
                    );
                }
            }
        }
    }

    /// Finds the lines that lie inside their clip, which the clamped set draws without a clip test.
    /// Only the `kept` lines that are in the ring are routed.
    fn route_lines(&mut self, scene: &Scene, kept: u32) {
        if !self.pipelines.has_clamped_set() {
            return;
        }
        let Some(sc) = &self.swapchain else {
            return;
        };
        let surface = Size {
            w: sc.extent.width,
            h: sc.extent.height,
        };
        self.line_routes.fill(scene, surface, kept);
    }

    /// Binds a pipeline with everything it reads. `offset` is that of the instances in the ring.
    ///
    /// # Safety
    /// `cmd` is recording inside the render pass.
    unsafe fn bind_batch_pipeline(
        &self,
        cmd: vk::CommandBuffer,
        pipeline: vk::Pipeline,
        layout: vk::PipelineLayout,
        push: [f32; 4],
        set: Option<vk::DescriptorSet>,
        offset: u64,
    ) {
        let d = &self.gpu.device;
        // SAFETY: `cmd` is recording inside the render pass (caller). The handles belong to this
        // device and outlive the frame.
        unsafe {
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
            d.cmd_push_constants(
                cmd,
                layout,
                vk::ShaderStageFlags::VERTEX,
                0,
                bytemuck::bytes_of(&push),
            );
            if let Some(set) = set {
                d.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    layout,
                    0,
                    &[set],
                    &[],
                );
            }
            d.cmd_bind_vertex_buffers(cmd, 0, &[self.ring_buffer.buffer], &[offset]);
        }
    }

    /// Writes the frame's instances into its ring slice and sets `frame_layout`. Returns the byte
    /// offset and the count of each array, and whether the frame was hashed, which partial redraw
    /// asks for with `facts`.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on, so no submission reads its ring slice.
    unsafe fn write_instances(
        &mut self,
        fi: usize,
        scene: &Scene,
        facts: Option<FrameFacts>,
    ) -> ([(u64, u32); ARRAYS], bool) {
        let surface = self.split_surface();
        let ask = PackingAsk {
            sequence_numbers: self.sequence_numbers,
            split: surface.is_some(),
            depth: self.records_depth(),
        };
        let packing = choose_packing(ask, || self.numbers_fit(scene));
        let ring_buffer = &mut self.ring_buffer;
        let write = |offset: u64, bytes: &[u8]| {
            // SAFETY: the packer writes only inside `Ring::slice(fi, ..)`, which no submission
            // reads (this function's contract).
            unsafe { ring_buffer.write(offset, bytes) }
        };
        #[cfg(any(test, feature = "lab"))]
        let tracking = facts
            .zip(self.partial.as_mut())
            .map(|(facts, partial)| partial.tracking(facts));
        #[cfg(not(any(test, feature = "lab")))]
        let tracking = facts.and(None);
        let request = PackRequest {
            ring: &self.ring,
            frame: fi as u32,
            scene,
            glass: self.glass.form(),
            packing,
            // Read only for a split frame, which has a surface.
            surface: surface.unwrap_or(Size { w: 0, h: 0 }),
        };
        let packed = pack_frame(request, tracking, write, &mut self.runs);
        self.frame_layout = FrameLayout::of(&packed);
        self.glass.note_packed(packed);
        if packed.dropped {
            self.warn(WARN_RING_OVERFLOW);
        }
        if packed.split_skipped {
            self.warn(WARN_OPAQUE_SPLIT_SKIPPED);
        }
        (packed.arrays, packed.damage.is_some())
    }

    /// The surface a frame is split for, or `None` when it must not be split.
    fn split_surface(&self) -> Option<Size> {
        let app_frame = self.retention_frame_kind().runs_lab_passes();
        let usable = app_frame
            && opaque_path_ready(
                self.sequence_numbers,
                self.pipelines.has_opaque_runs(),
                self.pipeline_set,
            );
        let sc = self.swapchain.as_ref().filter(|_| usable)?;
        Some(Size {
            w: sc.extent.width,
            h: sc.extent.height,
        })
    }

    /// Whether a split frame is drawn with depth. All images have a depth framebuffer or none has.
    fn records_depth(&self) -> bool {
        self.uses_depth()
            && self
                .swapchain
                .as_ref()
                .is_some_and(|sc| sc.depth_framebuffer(0).is_some())
    }

    /// Whether `scene`'s paint-order numbers fit into the depth values.
    fn numbers_fit(&mut self, scene: &Scene) -> bool {
        match frame_ordering(scene) {
            FrameOrdering::Depth => true,
            FrameOrdering::Runs => {
                self.warn(WARN_DEPTH_SEQUENCE_FULL);
                false
            }
        }
    }
}
