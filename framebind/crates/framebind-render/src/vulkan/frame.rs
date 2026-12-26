//! Per-frame work of [`VulkanBackend`]: the Vulkan calls behind [`FrameOps`] (fence, acquire,
//! submit, present), applying atlas uploads, writing instances to the ring and recording the
//! command buffer.

use std::time::Instant;

use ash::vk;

use super::atlas_texture::{AtlasTexture, ensure_staging};
use super::depth::begin_depth_pass;
use super::flow::FrameOps;
use super::glass::{BackdropSource, MainPass};
use super::lab::{
    CheckFrame, Retention, WARN_IDENTITY_UNAVAILABLE, WARN_REPLAY_UNAVAILABLE,
    record_retention_commands,
};
use super::occlusion::{Closing, PassBMarks, PassBQuery, eligible_for_sample, pass_b_drawn_px};
use super::partial::{
    PartialRedraw, PassCommands, PassHandles, PassRequest, PassTarget, begin_pass_with_state,
    choose_pass,
};
use super::pictures::{PictureCopies, picture_copies, stage_frame, texture_push};
use super::present_region::{PresentRegion, PresentTarget, select_present_region};
use super::present_time::chain_present_time;
use super::purge::clear_now;
use super::{VulkanBackend, WAIT_TIMEOUT_NS, vk_err};
use crate::backend::{Atlas, FrameStats, RenderError, TextureUpload, WARN_RING_OVERFLOW};
use crate::color::Rgba;
use crate::damage::{FrameFacts, atlas_uploaded};
use crate::draw_plan::PictureTextures;
use crate::draw_plan::{
    BindLayout, DrawPlan, FrameLayout, PackRequest, PackedFrame, PackingAsk, PipelineRef,
    PlannedFrame, SEQUENCE_BASE_OFFSET, SkippedFrame, Step, choose_packing, lab_users_run,
    opaque_path_ready, pack_frame, plan_draws, replay_skip_counts_warning, skip_counts_warning,
};
use crate::frame::{AtlasUse, PassPlan};
use crate::geometry::Size;
use crate::pack::ARRAYS;
use crate::pack::opaque::{
    FrameOrdering, WARN_DEPTH_SEQUENCE_FULL, WARN_OPAQUE_SPLIT_SKIPPED, frame_ordering,
};
use crate::pipelines::{PipelineSet, RenderPassUse};
use crate::scene::{Kind, Scene, kind_index};
use crate::upload_plan::{UploadPlan, plan_uploads};

impl AtlasUse {
    /// The atlases that exist. The frame being recorded uploads into them before its render
    /// pass, so a new one is ready to sample by then. The partial check's passes, recorded in the
    /// same command buffer after the frame's own, sample the same atlases.
    pub(super) fn existing(backend: &VulkanBackend) -> Self {
        Self {
            grey: backend.atlas.is_some(),
            color: backend.color_atlas.is_some(),
        }
    }

    /// The atlases that hold pixels from uploads already recorded in an earlier submission. A
    /// pass that runs before the frame's own commands may sample only these.
    pub(super) fn holding_pixels(backend: &VulkanBackend) -> Self {
        let holds =
            |atlas: &Option<AtlasTexture>| atlas.as_ref().is_some_and(AtlasTexture::holds_pixels);
        Self {
            grey: holds(&backend.atlas),
            color: holds(&backend.color_atlas),
        }
    }
}

/// The push constants a pipeline's bind carries: the viewport and the side of the atlas the
/// pipeline samples, for the grey kinds and for the colour glyph.
#[derive(Clone, Copy)]
struct Pushes {
    grey: [f32; 4],
    color: [f32; 4],
}

/// What a draw walk draws with besides the packed frame: the viewport, the atlases a glyph batch
/// may sample, and the pipeline set the colour-only kinds draw with.
#[derive(Clone, Copy)]
struct BatchView {
    viewport: vk::Viewport,
    atlases: AtlasUse,
    pipeline_set: PipelineSet,
}

/// What the frame's command buffer uploads before its render pass: the plans of both glyph
/// atlases, the picture steps with their staging regions, and the staging buffer that holds them.
pub(super) struct FrameUploads<'a> {
    atlases: [&'a UploadPlan<'a>; 2],
    pictures: (&'a [TextureUpload], &'a PictureCopies<'a>),
    staging: vk::Buffer,
}

/// The viewport that covers a surface of `extent`.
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

/// One frame of [`VulkanBackend`]: the backend and what it draws.
pub(super) struct Draw<'a> {
    pub backend: &'a mut VulkanBackend,
    pub scene: &'a Scene,
    pub clear: Rgba,
    /// The time the present of this frame is wanted at (`Backend::draw_at`). It lives in the
    /// frame, not in the backend, so a redraw, a purge's present or a retention check's present
    /// has none; the window keeps the time of an earlier present, which `plan_present_time`
    /// resets for such a present.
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
        // SAFETY: valid physical device and surface owned by `gpu`.
        let caps = unsafe {
            gpu.surface_fn
                .get_physical_device_surface_capabilities(gpu.physical, gpu.surface)
        }
        .map_err(vk_err)?;
        Ok((caps.current_extent.width, caps.current_extent.height))
    }

    fn wait_fence(&mut self, frame: usize) -> Result<(), vk::Result> {
        let fence = self.backend.frames[frame].in_flight;
        // SAFETY: the fence belongs to this device and is not destroyed while waited on.
        unsafe {
            self.backend
                .gpu
                .device
                .wait_for_fences(&[fence], true, WAIT_TIMEOUT_NS)
        }?;
        // SAFETY: the wait returned `Ok`, before `write_instances` writes the slot again.
        unsafe { self.backend.wipe_stranded_tail(frame) };
        // SAFETY: the wait returned `Ok`: the frame's last submission, which recorded the clears of
        // the picture textures it released, is done.
        unsafe { self.backend.settle_pictures(frame) };
        // SAFETY: as above: no submission of this slot, which zeroed the glass images it let go and wrote
        // the slot's timestamps, is running.
        unsafe {
            let b = &mut *self.backend;
            b.glass.settle(&b.gpu.device, frame, &mut b.warnings);
        }
        Ok(())
    }

    unsafe fn acquire(&mut self, frame: usize) -> Result<(u32, bool), vk::Result> {
        let b = &mut *self.backend;
        // `FrameLoop` acquires only with a swapchain; without one there is nothing current.
        let Some(sc) = &b.swapchain else {
            return Err(vk::Result::ERROR_OUT_OF_DATE_KHR);
        };
        // SAFETY: valid swapchain; the semaphore is unsignalled (caller).
        let acquired = unsafe {
            b.gpu.swapchain_fn.acquire_next_image(
                sc.handle,
                WAIT_TIMEOUT_NS,
                b.frames[frame].image_available,
                vk::Fence::null(),
            )
        };
        // A `SUBOPTIMAL` acquire is a sign of a rotated window: this frame's present passes no
        // region.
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
        if let Some(partial) = b.partial.as_mut() {
            partial.note_frame_start(start);
        }
        // The lab's retention check may make this frame its marker or a filler: an empty scene
        // cleared to the marker's or the filler's colour, in place of the app's. Without the
        // check this is the app's.
        let kind = b.retention_begin_frame(image);
        let marker = b.retention_clear_for(kind, self.clear);
        let empty = marker.map(|_| Scene::default());
        let (scene, clear) = match (&empty, marker) {
            (Some(empty), Some(marker)) => (empty, marker),
            _ => (self.scene, self.clear),
        };
        // SAFETY (whole block): handles are valid; the fence wait (caller) guarantees the
        // frame's previous command buffer, ring slice and staging buffer are no longer in
        // use, and the frame's acquire semaphore has been waited on by that submission.
        unsafe {
            b.record(frame, image, scene, clear, uploads)?;
            let f = &b.frames[frame];
            // A frame acquired from a swapchain finds it here; none is an out-of-date surface.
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
            // The glass work of a frame that has some goes first, as a batch of its own that waits for
            // no image; the one fence is signalled when both are done.
            let glass = b.glass.commands(frame);
            let ahead = [glass.unwrap_or_default()];
            let batches = [vk::SubmitInfo::default().command_buffers(&ahead), submit];
            let batches = &batches[usize::from(glass.is_none())..];
            // Reset only right before submitting so an early return never
            // leaves the fence unsignalled (the next wait would hang).
            b.gpu.device.reset_fences(&[f.in_flight]).map_err(vk_err)?;
            b.gpu
                .device
                .queue_submit(b.gpu.queue, batches, f.in_flight)
                .map_err(vk_err)?;
            b.glass.submitted(frame);
            // Only now does the frame's fence cover the retention copy, if it holds one.
            b.retention_submitted();
            // Only now are the slot's timestamp queries reset and written by a submission.
            if let Some(timer) = b.timing.as_mut() {
                timer.mark_submitted(frame);
            }
            // Likewise the occlusion query the frame's command buffer reset and recorded.
            if let Some(occlusion) = b.occlusion.as_mut() {
                occlusion.mark_submitted(frame);
            }
        }
        let elapsed = start.elapsed();
        b.last_render_ns = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        // After the timing: the check waits for the frame's fence, which the numbers must not
        // include.
        // SAFETY: `queue_submit` above succeeded with frame `frame`'s `in_flight` fence, and the
        // backend is used from one thread.
        unsafe { b.finish_check_frame(frame) };
        Ok(FrameStats {
            record_and_submit_us: u32::try_from(elapsed.as_micros()).unwrap_or(u32::MAX),
            ..FrameStats::default()
        })
    }

    unsafe fn present(&mut self, image: u32) -> Result<bool, vk::Result> {
        // None is an out-of-date surface, as `present` reports it.
        let sc = self
            .backend
            .swapchain
            .as_ref()
            .ok_or(vk::Result::ERROR_OUT_OF_DATE_KHR)?;
        let wait = [sc.render_finished[image as usize]];
        let swapchains = [sc.handle];
        // With present fences on, this present carries a fence of its own; without them `None`,
        // and the present is the one this backend always made.
        let fence = self.backend.take_present_fence();
        let fences = [fence.unwrap_or_default()];
        let mut fence_info = vk::SwapchainPresentFenceInfoEXT::default().fences(&fences);
        // With the extension on and a frame that changed a region, the present also says which
        // part of the image changed; otherwise no region and the present is as without it.
        let region = self.backend.present_region();
        let rects = region.as_ref().map_or(&[][..], PresentRegion::rects);
        let regions = [vk::PresentRegionKHR::default().rectangles(rects)];
        let mut regions_info = vk::PresentRegionsKHR::default().regions(&regions);
        // With the extension on and a frame that has a wanted time, the present also says when
        // the frame is meant to be shown. A present without one, after one that had one, says
        // "automatic" so the window drops the old time; otherwise nothing is chained and the
        // present is as without the extension (`plan_present_time`).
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
        if region.is_some() {
            present = present.push_next(&mut regions_info);
        }
        present = chain_present_time(present, &mut times_info, &plan);
        let b = &*self.backend;
        // SAFETY: `image` was submitted (caller), signalling `wait` when it finishes. The fence,
        // when there is one, is unsignalled and belongs to no other present (`PresentFences`
        // hands out each fence once until it signalled and was reset), and one fence goes with
        // the one swapchain. A region is chained only when `present_region` gave one, which it
        // does only on a device made with `VK_KHR_incremental_present` and for a swapchain made
        // with the `IDENTITY` pre-transform. Its list has one entry for the present's one
        // swapchain, and the rectangles that entry points to (`region`, which lives to the end of
        // this function, so does the array the present info points at) are non-empty, each
        // inside the swapchain's image extent, which under `IDENTITY` is `VkRectLayerKHR`'s
        // bound (`PresentRegion::of`, `select_present_region`), and in layer 0 of an image that
        // has the one layer `Swapchain::new` asks for (`image_array_layers(1)`). A time (a
        // wanted one or the automatic one) is chained only when `next_present_time` gave one,
        // which it does only on a device made with `VK_GOOGLE_display_timing`; its list has one entry for the present's one
        // swapchain (`swapchainCount` is 1 in both structures), and `times`, which lives to the
        // end of this function like the array the present info points at, holds that entry.
        let presented = unsafe { b.gpu.swapchain_fn.queue_present(b.gpu.queue, &present) };
        // A present that failed to enqueue (out of memory) gives its fence back; any other fence
        // stays, an out-of-date present's too: it is not confirmed to signal, so the swapchain's
        // retirement waits for it with a timeout (`present_left_fence_unused`).
        self.backend.note_presented_fence(fence, presented);
        // A `SUBOPTIMAL` present is a sign of a rotated window: the next present passes no region.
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
        if let (Some(partial), Some(sc)) = (b.partial.as_mut(), b.swapchain.as_mut()) {
            partial.commit(&mut sc.history, image);
        }
    }

    fn fail_frame(&mut self) {
        self.backend.glass.frame_failed();
        if let Some(partial) = self.backend.partial.as_mut() {
            partial.fail();
        }
    }

    unsafe fn abandon(&mut self, frame: usize, image: u32) {
        // SAFETY: the loop calls this only for an image acquired with frame `frame`'s semaphore
        // whose submit failed (`FrameOps::abandon`'s contract), which is the duty of the release.
        unsafe { self.backend.release_acquired_image(frame, image) };
    }

    fn warn(&mut self, kind: &'static str) {
        self.backend.warn(kind);
    }
}

impl VulkanBackend {
    /// Uploads atlas changes and writes instances for frame `fi`, then
    /// records its command buffer. Returns nothing to submit on error.
    ///
    /// # Safety
    /// Frame `fi`'s fence has been waited on, and `image` was acquired.
    unsafe fn record(
        &mut self,
        fi: usize,
        image: u32,
        scene: &Scene,
        clear: Rgba,
        uploads: &[TextureUpload],
    ) -> Result<(), RenderError> {
        let max_side = self.gpu.limits.max_image_dimension2_d;
        let side = |t: &Option<AtlasTexture>| t.as_ref().map(|a| a.side);
        // Both atlases share the frame's staging buffer: color bytes follow the grey ones.
        let grey = plan_uploads(uploads, Atlas::Grey, side(&self.atlas), max_side, 0);
        let color = plan_uploads(
            uploads,
            Atlas::Color,
            side(&self.color_atlas),
            max_side,
            grey.staging_bytes,
        );
        // The picture creates' pixels follow the colour atlas's bytes in the same buffer.
        let pictures = picture_copies(uploads, color.staging_bytes);
        for &w in grey.warnings.iter().chain(&color.warnings) {
            self.warn(w);
        }
        // SAFETY (whole body): the device is valid; the frame's previous
        // submission has finished (caller), so its staging buffer, ring slice
        // and command buffer are free; recreating an atlas waits for idle, and no command
        // buffer is recording at that point (`begin_frame_commands` comes after it).
        unsafe {
            self.resize_atlases(&grey, &color)?;
            let gpu = &self.gpu;
            // SAFETY: frame `fi`'s fence was waited on (this function's contract), so the
            // copies that read its last upload's bytes have finished: they can be wiped, and
            // the buffer replaced and written.
            let staging_buffer = stage_frame(
                &mut self.frames[fi].staging,
                [&grey, &color],
                &pictures,
                |slot, bytes, shrink| ensure_staging(gpu, slot, bytes, shrink),
            )?;

            let facts = self.partial_facts(clear, uploads);
            // SAFETY: the device is valid (this function's contract).
            self.begin_glass(scene, clear, uploads);
            // SAFETY: frame `fi`'s fence was waited on (this function's contract), which is
            // `write_instances`' duty.
            let (offsets, hashed) = self.write_instances(fi, scene, facts);
            if let Some(partial) = self.partial.as_mut() {
                partial.grow(self.glass.form());
            }
            self.route_lines(scene, offsets[kind_index(Kind::Line)].1);
            let query = self.plan_occlusion(scene);
            // SAFETY: frame `fi`'s fence was waited on and `write_instances` wrote the frame's
            // instances (above); the atlases were resized above and no command buffer of the
            // frame is recording.
            self.run_lab_passes(fi, scene, clear, offsets);
            let request = PassRequest {
                clear,
                plan: self.pass_plan(image, hashed),
            };
            // SAFETY: frame `fi`'s fence was waited on and `image` was acquired (this function's
            // contract); no command buffer of this backend is recording.
            self.begin_check_frame(fi, image);
            let uploads = FrameUploads {
                atlases: [&grey, &color],
                pictures: (uploads, &pictures),
                staging: staging_buffer,
            };
            let (cmd, viewport, draws) = self.begin_frame_commands(fi, image, request, uploads)?;
            let atlases = AtlasUse::existing(self);
            // SAFETY: `cmd` is recording inside the frame's render pass, which
            // `begin_frame_commands` began (it also reset the frame's occlusion query, outside the
            // pass), the ring slice holds `offsets` (`write_instances`), and the atlases and
            // pipelines are the backend's own, as the layout `write_instances` set needs.
            self.draw_app_frame(cmd, scene, offsets, (viewport, atlases), draws, query);
            let d = &self.gpu.device;
            d.cmd_end_render_pass(cmd);
            #[cfg(all(test, target_os = "linux"))]
            self.record_capture(cmd, image);
            if let Some(timer) = &self.timing {
                // SAFETY: `cmd` is recording outside the render pass, which just ended, and
                // `begin_frame_commands` recorded this slot's reset into it.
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
            // SAFETY: `cmd` is frame `fi`'s, recording outside a render pass, after the frame's
            // pass (the lab's, when the check is armed: `begin_frame_commands`); its uploads were
            // recorded before the pass, `offsets` are in its ring slice, and its fence was waited
            // on.
            self.record_check_commands(cmd, &check);
            self.gpu.device.end_command_buffer(cmd).map_err(vk_err)
        }
    }

    /// Draws the lab's replay and readback passes for the frame being recorded. Only the app's
    /// own frames run them (its numbers never describe the retention check's marker, held or copy
    /// frames), and each user only for a layout it can draw ([`lab_users_run`]): replay draws a
    /// depth frame with the lab's depth pass, and the readback checks, which compare two
    /// colour-only pipeline sets, never do. The first frame a live readback check skips for its
    /// layout counts one `IdentityUnavailable` ([`skip_counts_warning`]). A frame skipped for a
    /// lab with no depth pass, which the lab's start order rules out, is counted defensively
    /// ([`replay_skip_counts_warning`] for replay). The opaque check packs its own frames, so it
    /// runs on every app frame, and packs them in the tail of slot `fi`'s ring slice.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on and `write_instances` wrote the frame's instances at
    /// `offsets`, the atlases are not being recreated and no command buffer of the frame is
    /// recording.
    unsafe fn run_lab_passes(
        &mut self,
        fi: usize,
        scene: &Scene,
        clear: Rgba,
        offsets: [(u64, u32); ARRAYS],
    ) {
        let app_frame = self.retention_frame_kind().runs_lab_passes();
        let layout = self.frame_layout;
        let lab = self.lab_features();
        self.count_skipped_frame(SkippedFrame {
            app_frame,
            layout,
            lab,
            noted: self.depth_skip_noted,
            replay_noted: self.replay_skip_noted,
        });
        let users = lab_users_run(app_frame, layout, lab.depth);
        // SAFETY: this function's contract; a lab frame waits for its own submission. Each call
        // runs only for a layout the lab can draw (`lab_users_run`), so a depth frame reaches
        // replay only when the lab has its depth pass, and never reaches the readback.
        unsafe {
            if users.replay {
                self.replay_frame(scene, clear, offsets);
            }
            if users.readback {
                self.identity_frame(scene, clear, offsets);
            }
            if users.opaque {
                self.opaque_check_frame(fi, scene, clear, offsets);
            }
        }
    }

    /// Counts the warnings of a frame the lab's passes skip, each once.
    fn count_skipped_frame(&mut self, skipped: SkippedFrame) {
        if skip_counts_warning(skipped) {
            self.depth_skip_noted = true;
            self.warn(WARN_IDENTITY_UNAVAILABLE);
        }
        if replay_skip_counts_warning(skipped) {
            self.replay_skip_noted = true;
            self.warn(WARN_REPLAY_UNAVAILABLE);
        }
    }

    /// Recreates each atlas whose plan resizes it, after the device is idle, and binds the new
    /// texture to its pipelines. The old texture is cleared to zero before it is freed; when
    /// that clear fails, the old texture stays in its slot (the backend's drop clears and
    /// frees it) and the error is returned.
    ///
    /// # Safety
    /// The device is valid, and no command buffer of this backend is recording.
    unsafe fn resize_atlases(
        &mut self,
        grey: &UploadPlan<'_>,
        color: &UploadPlan<'_>,
    ) -> Result<(), RenderError> {
        // SAFETY (whole body): the device is valid (caller); recreating an atlas waits for
        // idle first, so the old texture is unused when it is cleared and destroyed, and
        // frame 0's command buffer is not pending; no command buffer is recording (caller);
        // `init` allocates every frame's command buffer from a pool it creates with
        // `RESET_COMMAND_BUFFER`, as `clear_now` requires.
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
                // Fail-closed: a failed clear fails the frame, which poisons the frame loop,
                // and the host drops the backend, whose drop clears and frees this atlas.
                clear_now(&self.gpu, self.frames[0].cmd, slot.as_ref().into_iter())
                    .map_err(vk_err)?;
                if let Some(mut old) = slot.take() {
                    old.destroy(&self.gpu.device);
                }
                let texture = AtlasTexture::new(&self.gpu, atlas, side)?;
                self.pipelines
                    .bind_atlas(&self.gpu.device, atlas, texture.view);
                *slot = Some(texture);
            }
        }
        Ok(())
    }

    /// Resets and begins frame `fi`'s command buffer, records the atlas uploads and the picture
    /// steps from the frame's staging buffer, and begins the render pass into `image` (`begin_frame_pass`): the depth
    /// pass for a depth frame, else as `request` says (the pass that clears the surface, or the
    /// pass that loads the image and clears the region's box), with its viewport and scissor.
    /// Returns the command buffer, the viewport (the whole surface in every case) and whether the
    /// frame's batches are to be recorded: a pass that only keeps what the image holds (the look
    /// check's held frame, a region with no pixel) records none.
    ///
    /// # Safety
    /// Frame `fi`'s fence has been waited on, and `image` was acquired. A `request` that loads
    /// comes from `pass_plan`, which gives one only for an image that a present went through,
    /// so it holds `PRESENT_SRC_KHR`.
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
        // SAFETY (whole body): the device is valid; the frame's previous submission has
        // finished (caller), so its command buffer is free to reset and record. An atlas whose
        // `initialized` is set is in `SHADER_READ_ONLY_OPTIMAL` when `cmd` runs: every earlier
        // upload, submitted before on the one queue, ended there, and a texture
        // `record_wipe` cleared is destroyed, or kept only by a failed frame, after which the
        // poisoned loop records nothing more.
        unsafe {
            let d = &self.gpu.device;
            let cmd = self.frames[fi].cmd;
            // None, as in `submit`, is an out-of-date surface.
            if self.swapchain.is_none() {
                return Err(RenderError::OutOfDate);
            }
            d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())
                .map_err(vk_err)?;
            let begin = vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
            d.begin_command_buffer(cmd, &begin).map_err(vk_err)?;
            if let Some(timer) = self.timing.as_mut() {
                // SAFETY: `cmd` was just begun, outside a render pass, on the draw queue
                // family the timer's clock was made for, and frame `fi`'s fence was waited on
                // (this function's contract). It comes before the uploads, so the span covers
                // them.
                timer.start_frame(d, cmd, fi);
            }
            if let Some(occlusion) = self.occlusion.as_mut() {
                // SAFETY: `cmd` was just begun, outside a render pass, on the graphics queue
                // family, and frame `fi`'s fence was waited on (this function's contract). The
                // render pass of the frame begins below this call, after the reset it records.
                occlusion.start_frame(d, cmd, fi);
            }
            // SAFETY: frame `fi`'s fence was waited on (this function's contract). A frame that draws a
            // glass backdrop uploads to the atlases in the buffer that draws it, which runs first.
            let ahead = self.glass.begin_commands(d, fi)?.unwrap_or(cmd);
            if let Some(atlas) = self.atlas.as_mut() {
                atlas.record_uploads(d, ahead, staging_buffer, grey);
            }
            if let Some(atlas) = self.color_atlas.as_mut() {
                atlas.record_uploads(d, ahead, staging_buffer, color);
            }
            // SAFETY: `ahead` is recording outside a render pass and has the atlases' uploads, which leave
            // them ready to sample; the ring holds the frame's instances (`write_instances`).
            self.record_glass(fi, ahead, request.clear)?;
            // SAFETY: `cmd` is frame `fi`'s, recording outside a render pass; the frame's fence was
            // waited on and its pictures settled (`wait_fence`); `staging_buffer` holds `pictures`,
            // made from `steps` (`record`).
            self.apply_pictures((fi, cmd), staging_buffer, steps, pictures)?;
            let sc = self.swapchain.as_ref().ok_or(RenderError::OutOfDate)?;
            if let Some(retention) = self
                .retention
                .as_mut()
                .filter(|r| r.frame_kind().records_before_pass())
            {
                // SAFETY: `cmd` is frame `fi`'s and is recording outside a render pass, the
                // frame's fence was waited on, and `image` was acquired with the semaphore the
                // frame's submit waits for (this function's contract). The image was presented
                // before, so it holds `PRESENT_SRC_KHR`; a copy frame exists only when the byte
                // check is armed on a swapchain that has `TRANSFER_SRC`, and a held frame only
                // after a frame of the check drew into this image.
                record_retention_commands(&self.gpu, sc, retention, cmd, fi, image);
            }
            // SAFETY: `cmd` was just begun and recorded the frame's uploads, outside a render
            // pass, and `image` was acquired (this function's contract).
            let (viewport, draws) = self.begin_frame_pass(fi, cmd, image, request)?;
            Ok((cmd, viewport, draws))
        }
    }

    /// Begins the render pass of the frame being recorded into `cmd`: the depth pass for a depth
    /// frame ([`FrameLayout::pass`], with the depth framebuffer of `image`), else the pass
    /// `request` asks for. Returns the viewport and whether the batches are to be recorded.
    ///
    /// # Safety
    /// `cmd` is frame `fi`'s, recording outside a render pass, after the frame's uploads and any
    /// retention commands, and `image` was acquired with the semaphore the frame's submit waits
    /// for at `COLOR_ATTACHMENT_OUTPUT`. A `request` that loads comes from `pass_plan`, which
    /// gives one only for an image that a present went through, so it holds `PRESENT_SRC_KHR`.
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
            // A depth frame draws only into the depth pass, with the depth framebuffer made for
            // the image; `pass_plan` made its plan a clear.
            let framebuffer = sc
                .depth_framebuffer(image)
                .ok_or(RenderError::Unsupported("depth framebuffer"))?;
            // With the partial check armed on this frame the pass is the lab's depth pass (the
            // colour ends in `COLOR_ATTACHMENT_OPTIMAL`, so the check's copy follows in order),
            // compatible with the framebuffer made for the production depth pass.
            let pass = self.check_depth_pass(fi, self.pipelines.depth_pass());
            let clearing = PassCommands::of(PassPlan::Clear, (sc.extent.width, sc.extent.height));
            if let Some(partial) = self.partial.as_mut() {
                partial.note_redrawn(&clearing);
            }
            // SAFETY: the caller's duties; `pass` is the depth pass or the lab's (compatible: they
            // differ in the colour attachment's final layout only) and `framebuffer` was made for
            // the depth pass over `image`'s colour view, of the swapchain's extent
            // (`Swapchain::add_depth`); a depth frame exists only with the depth groups made
            // (`records_depth`).
            let viewport = unsafe {
                begin_depth_pass(d, cmd, (pass, framebuffer), (sc.extent, request.clear))
            };
            return Ok((viewport, clearing.draws));
        }
        let hold = self.retention.as_ref().and_then(Retention::hold_pass);
        // With the partial check armed for this frame the passes end in
        // `COLOR_ATTACHMENT_OPTIMAL`, so the check's copy follows the pass in order.
        let passes = self.check_pass_handles(
            fi,
            PassHandles {
                hold,
                production: self.pipelines.render_pass,
                load: self.partial.as_ref().map(PartialRedraw::load_pass),
            },
        );
        let (render_pass, commands) =
            choose_pass(request.plan, (sc.extent.width, sc.extent.height), passes);
        // The frame report's `damage_pixels` describes the app's own frames only.
        if self.retention_frame_kind().runs_lab_passes()
            && let Some(partial) = self.partial.as_mut()
        {
            partial.note_redrawn(&commands);
        }
        let target = PassTarget {
            render_pass,
            framebuffer: sc.framebuffers[image as usize],
            // Only a barrier uses the handle, and a plan that loads exists only for an image
            // the swapchain listed (`pass_plan`).
            image: sc.image_handle(image).unwrap_or_default(),
        };
        // SAFETY: the caller's duties. A loading pass comes with its barrier from
        // `PRESENT_SRC_KHR`, the layout of an image that a present went through, which is the only
        // image `pass_plan` gives a region; the pass that clears starts from `UNDEFINED`; a held
        // frame's barrier was recorded before this call (`record_retention_commands`). The render
        // pass is the one `commands.load` says, and `PassCommands::of` checked the areas against
        // the swapchain's extent, which is the framebuffer's.
        let viewport = unsafe {
            begin_pass_with_state(d, cmd, &target, &commands, (request.clear, sc.extent))
        };
        Ok((viewport, commands.draws))
    }

    /// Plans the glass of the frame about to be packed and makes what it lacks. A lab check that draws the
    /// frame before its own commands run would sample backdrops that are not drawn then, and the retention
    /// check's frames are not the app's: with either live the frame's surfaces are their fallbacks. The
    /// partial check draws after the frame's pass, from the same backdrops, so it holds nothing.
    ///
    /// # Safety
    /// The device is valid, and no command buffer of the frame is recording.
    unsafe fn begin_glass(&mut self, scene: &Scene, clear: Rgba, uploads: &[TextureUpload]) {
        let Some((w, h)) = self.swapchain_extent() else {
            return;
        };
        let held = self.lab_draws_ahead() || self.retention.is_some();
        let facts = FrameFacts {
            surface: Size { w, h },
            clear,
            atlas_uploaded: atlas_uploaded(uploads),
        };
        let main = MainPass {
            colour_only: self.pipelines.render_pass,
            depth: self.pipelines.depth_pass(),
            atlas_set_layout: self.pipelines.texture_set_layout(),
        };
        // SAFETY: `init` made the device, the passes, the set layout and the command pool, whose buffers may
        // be reset one by one (`RESET_COMMAND_BUFFER`).
        unsafe {
            self.glass.begin(
                (&self.gpu, self.command_pool, main),
                (scene, facts),
                (Instant::now(), held),
                &mut self.warnings,
            );
        }
    }

    /// Records the glass work of frame `fi`, cleared to `clear`, into `cmd` ([`GlassPass::record`]).
    ///
    /// [`GlassPass::record`]: super::glass::GlassPass::record
    ///
    /// # Safety
    /// `cmd` is the buffer `GlassPass::begin_commands` gave for frame `fi`, or the frame's own when it gave
    /// none; it is recording outside a render pass, after the frame's atlas uploads. Frame `fi`'s fence was
    /// waited on, and its ring slice holds what `write_instances` wrote.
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
            clear,
        };
        // SAFETY: this function's contract.
        unsafe { self.glass.record(&self.gpu, fi, cmd, &source) }
    }

    /// The region the present of the frame just recorded passes ([`select_present_region`] over
    /// the device, the frame's own damage, the swapchain and the surface's origin).
    fn present_region(&self) -> Option<PresentRegion> {
        let damage = self.partial.as_ref().and_then(PartialRedraw::frame_damage);
        let target = self.swapchain.as_ref().map(|sc| PresentTarget {
            extent: (sc.extent.width, sc.extent.height),
            pre_transform: sc.pre_transform,
            signal: sc.present_signal,
        });
        select_present_region(
            self.gpu.incremental_present,
            damage,
            target.as_ref(),
            self.region_origin,
        )
    }

    /// What partial redraw needs to know about the frame about to be packed: `Some` only with
    /// the path on, a swapchain, and the app's own frame ([`PartialRedraw::frame_facts`]). An
    /// atlas upload in the frame is a change the instances do not show; a picture upload is not
    /// one ([`atlas_uploaded`]).
    fn partial_facts(&mut self, clear: Rgba, uploads: &[TextureUpload]) -> Option<FrameFacts> {
        // `Ordinary` is the app's own frame, and the only kind the lab's passes run for; every
        // other kind is a frame of the retention check.
        let app_frame = self.retention_frame_kind().runs_lab_passes();
        let partial = self.partial.as_mut()?;
        let sc = self.swapchain.as_ref()?;
        let surface = Size {
            w: sc.extent.width,
            h: sc.extent.height,
        };
        partial.frame_facts(app_frame, surface, clear, atlas_uploaded(uploads))
    }

    /// What the frame just hashed into `image` redraws: a region only when the frame was hashed
    /// and the swapchain lists the image, else the whole surface. A depth frame always takes the
    /// whole surface ([`FrameLayout::pass_plan`]).
    fn pass_plan(&self, image: u32, hashed: bool) -> PassPlan {
        let plan = match (&self.partial, &self.swapchain) {
            (Some(partial), Some(sc)) if hashed && sc.image_handle(image).is_some() => {
                partial.plan(&sc.history, image)
            }
            _ => PassPlan::Clear,
        };
        self.frame_layout.pass_plan(plan)
    }

    /// Plans the occlusion query of the frame about to be recorded: one for a depth frame of the
    /// app when a sample is due (once a second), with the area pass B rasterises priced then and
    /// only then, and gives that query. With no query pool (the report is off, or the device draws
    /// without depth) this is the one branch the occlusion path adds to `record`.
    fn plan_occlusion(&mut self, scene: &Scene) -> Option<PassBQuery> {
        // Taken out of `self` so the frame's layout and swapchain can be read while it plans;
        // put back below.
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

    /// Draws the app's own frame, the one production call that carries an occlusion query: the
    /// frame's planned `query` ([`VulkanBackend::plan_occlusion`]) goes round pass B. The look
    /// check's `Hold` frame and a region with no pixel load the image and draw nothing (`draws`),
    /// and a query planned for such a frame is begun and ended empty, so it is never left reset
    /// and unavailable.
    ///
    /// # Safety
    /// As [`VulkanBackend::draw_own_batches_with`], with the frame's render pass begun in `cmd`
    /// and `query`, when given, reset before that pass (`begin_frame_commands`).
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
            // SAFETY: `cmd` is recording inside the frame's render pass (`begin_frame_pass`,
            // called by `begin_frame_commands`), the ring slice holds `offsets`
            // (`write_instances`), `frame_layout` and `runs` are the ones `write_instances`
            // packed, and `query` was reset in `cmd` before that pass (`start_frame`) and is
            // not active: `draw_batches_with` begins it once.
            let planned = unsafe { self.draw_own_batches_with(cmd, scene, offsets, view, query) };
            // The app's own frame alone counts its missing pictures, once.
            self.note_planned_pictures(planned);
        } else if let Some(query) = query {
            // SAFETY: `cmd` is recording inside the render pass and the query was reset before it
            // (this function's contract), and nothing began it: no batch was drawn.
            unsafe { Closing::BeginAndEnd(query).record(&self.gpu.device, cmd) };
        }
    }

    /// Draws the backend's own frame with no occlusion query, as the lab's passes do:
    /// [`VulkanBackend::draw_own_batches_with`] with none.
    ///
    /// # Safety
    /// As [`VulkanBackend::draw_batches`], with the frame's ring slice holding `offsets` and
    /// `frame_layout` and `runs` describing it.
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
        // SAFETY: this function's contract; no query is passed. A lab pass counts no missing
        // picture: the app's frame does.
        let _ = unsafe { self.draw_own_batches_with(cmd, scene, offsets, view, None) };
    }

    /// Draws the backend's own frame: [`VulkanBackend::draw_batches_with`] with the layout the
    /// packer gave the frame (`frame_layout`) and its runs (`runs`), which are taken out of `self`
    /// for the call and put back. Returns what the draw plan found of the pictures.
    ///
    /// # Safety
    /// As [`VulkanBackend::draw_batches_with`], with the frame's ring slice holding `offsets` and
    /// `frame_layout` and `runs` describing it.
    unsafe fn draw_own_batches_with(
        &mut self,
        cmd: vk::CommandBuffer,
        scene: &Scene,
        offsets: [(u64, u32); ARRAYS],
        view: BatchView,
        query: Option<PassBQuery>,
    ) -> PlannedFrame {
        // Taken out of `self` while `draw_batches_with` borrows the rest; put back below. Moving
        // the `Vec` moves no heap memory.
        let runs = std::mem::take(&mut self.runs);
        let packed = PackedFrame {
            offsets,
            layout: self.frame_layout,
            runs: &runs,
        };
        // SAFETY: this function's contract: the ring slice holds `offsets` and the backend's own
        // layout and runs describe it; the rest is the caller's.
        let planned = unsafe { self.draw_batches_with(cmd, scene, packed, view, query) };
        self.runs = runs;
        planned
    }

    /// Records the draws of `scene`'s batches into `cmd`, from the ring offsets and counts
    /// `packed.offsets`, as [`plan_draws`] orders them for the layout `packed` carries: with the
    /// pipelines of `pipeline_set` for the kinds that have a variant in the colour-only pass, or
    /// pass A and pass B in the depth pass. A glyph batch whose atlas `atlases` does not allow is
    /// skipped. A line batch draws as runs by route. It reads the backend's frame layout and runs
    /// nowhere: `packed` has them. It does read `line_routes`, filled for the app frame's kept
    /// lines, which every packing of a frame shares.
    ///
    /// # Safety
    /// `cmd` is recording, inside the render pass of `packed.layout` (the depth pass for a
    /// depth frame, a colour-only pass the pipelines are compatible with otherwise), the ring
    /// slice holds `packed.offsets` and `packed.layout` and `packed.runs` describe it, each atlas
    /// `atlases` allows is in `SHADER_READ_ONLY_OPTIMAL` when `cmd` reaches the draws, and the
    /// pipelines the layout names exist: those of `pipeline_set` (`PipelineSet::Position` only
    /// after `Pipelines::create_position_set` succeeded, and `PipelineSet::Clamped` only after
    /// `Pipelines::create_clamped_set` succeeded (`make_clamped_pipelines`), which makes the
    /// clamped line too), the flat pipeline of the pass for a split frame
    /// (`Pipelines::create_opaque_runs`, and for a depth frame `create_depth_groups`). It records
    /// no occlusion query: the lab's draws call this.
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
        // SAFETY: this function's contract; no query is passed. A lab pass counts no missing
        // picture: the app's frame does.
        let _ = unsafe { self.draw_batches_with(cmd, scene, packed, view, None) };
    }

    /// [`VulkanBackend::draw_batches`] with `query`, when there is one, round pass B: begun
    /// before the first step that binds a pass B pipeline and ended after the last step
    /// ([`PassBMarks`]); a frame with no pass B step begins and ends it with nothing between.
    /// Returns what the draw plan found of the pictures: the slots it drew nothing for.
    ///
    /// # Safety
    /// As [`VulkanBackend::draw_batches`], and `query`, when given, was reset earlier in `cmd`,
    /// outside any render pass, belongs to this backend's pool and is not active.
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
        // The push constants carry the side of the atlas the pipeline samples.
        let push_for = |t: &Option<AtlasTexture>| {
            let side = t.as_ref().map_or(1.0, |a| a.side as f32);
            [viewport.width, viewport.height, side, side]
        };
        let pushes = Pushes {
            grey: push_for(&self.atlas),
            color: push_for(&self.color_atlas),
        };
        // Taken out of `self` while the plan borrows the rest; put back below.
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
            // The slots with a texture now: before the frame's own picture steps for a lab pass that
            // runs ahead of them, after them for the frame and the passes recorded after it.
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
                // SAFETY: `cmd` is recording inside the layout's render pass, the query was
                // reset earlier in `cmd` outside any pass and is not active (the caller), and
                // `PassBMarks` gives it once, so it is begun once.
                unsafe { query.begin(device, cmd) };
            }
            // SAFETY: `cmd` is recording inside the layout's render pass, the ring slice holds
            // `packed.offsets` and the pipelines the plan names exist (all the caller's); the
            // plan binds a pipeline before it draws or pushes a number for it.
            unsafe { this.carry_out(cmd, step, (packed.offsets, pushes)) };
        });
        // SAFETY: `cmd` is recording inside the render pass after the last step; the query was
        // begun by the walk above, or is begun here, exactly when `marks` says so.
        unsafe { marks.finish().record(device, cmd) };
        self.batches = batches;
        planned
    }

    /// Carries out one step of a frame's plan: binds a pipeline with its layout, viewport and
    /// atlas push constants, its descriptor set and the ring array as the instance buffer, pushes
    /// a glyph batch's paint-order number, or draws.
    ///
    /// # Safety
    /// `cmd` is recording inside a render pass the step's pipeline is compatible with, the
    /// frame's ring slice holds `offsets`, the pipeline a `Bind` names exists, and a `Draw` or a
    /// `GlyphBase` follows the `Bind` of the pipeline it is for (`plan_draws` keeps that order).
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
                let [w, h, ..] = pushes.grey;
                let push = [w, h, draw.size.w as f32, draw.size.h as f32];
                // SAFETY: `cmd` is recording inside the render pass (caller), which the pipeline was made
                // for; the set was made with the layout's set layout, over images that the frame's glass
                // work, or an earlier frame's, left ready to sample.
                unsafe {
                    let set = Some(draw.set);
                    let at = offsets[array].0;
                    self.bind_batch_pipeline(cmd, draw.pipeline, draw.layout, push, set, at);
                }
            }
            Step::GlassBase(base) => {
                let Some(draw) = self.glass.surface_draw(0, true) else {
                    return;
                };
                // SAFETY: `cmd` is recording inside the render pass with pass B's glass pipeline bound
                // (caller), whose layout this is, for every layer. The range is inside the layout's one push
                // constant range, for the stage it names.
                unsafe {
                    d.cmd_push_constants(
                        cmd,
                        draw.layout,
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
                // SAFETY: `cmd` is recording inside the render pass with a grey glyph pipeline
                // bound (caller), whose layout is `glyph_layout`. The range is inside the
                // layout's one push constant range (offset 16, 4 bytes of its 32), for the vertex
                // stage, the stage the range names.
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
                // SAFETY: `cmd` is recording inside the render pass with the pipeline and the ring
                // array of the step before bound (caller), and the instances `first..first + count`
                // are inside the count of that array in `offsets`, which the ring slice holds
                // (caller): `plan_draws` holds every draw to the kept counts (`kept`, `draw_slots`)
                // whatever a batch or a run says.
                unsafe { d.cmd_draw(cmd, 4, count, 0, first) };
            }
            Step::Texture(slot) => {
                // The plan gives this step only for a slot in `PictureTextures::held`, which has a
                // texture until the next picture steps are applied, after the draws.
                let Some((set, size)) = self.picture_texture(slot) else {
                    debug_assert!(false, "the plan names a slot with no texture");
                    return;
                };
                let push = texture_push([pushes.grey[0], pushes.grey[1]], size);
                // SAFETY: `cmd` is recording inside the render pass with the picture pipeline
                // bound (caller: the plan binds it before this step), whose layout is
                // `glyph_layout`; the push is 16 bytes at offset 0 of the layout's one range, for
                // the vertex stage it names, and `set` is a set of the atlases' layout, written
                // to name the slot's texture, which lives until a fence after this frame.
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

    /// Routes the frame's lines for the clamped set, when the set exists: which of them lie
    /// inside their clip and draw with no clip test. It runs where the frame's instances are
    /// written, from the same scene, routes only the `kept` lines the ring kept (the packed
    /// count), and reads the swapchain's extent as the surface the clip snaps to, which covers
    /// every area a pass of the frame shades. With no clamped set nothing is routed, so a frame
    /// that never draws with it has nothing added.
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

    /// Binds `pipeline` with its push constants, its descriptor set if any, and the ring at
    /// `offset` as its instance buffer.
    ///
    /// # Safety
    /// `cmd` is recording, inside the render pass.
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
        // SAFETY (whole body): `cmd` is recording inside the render pass (caller); the
        // pipeline, layout, set and ring buffer belong to this device and outlive the frame.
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

    /// Writes the frame's instances straight into its ring slice; returns the byte offset
    /// and the number of instances kept for shadows, quads, lines, glyphs and color glyphs (and,
    /// last, for the interiors of a split frame), and whether the frame was hashed. With `facts`
    /// (partial redraw on, the app's own frame) the packer hashes each instance for the damage
    /// tracker; without, it packs as it always did and hashes nothing. Sets `frame_layout` to how
    /// the frame was laid out, which decides how it is drawn, and counts the frame's warnings.
    ///
    /// With the opaque path off every frame is packed as before: one test of the path's flag.
    ///
    /// # Safety
    /// Frame `fi`'s fence was waited on, so no submission reads its ring slice.
    unsafe fn write_instances(
        &mut self,
        fi: usize,
        scene: &Scene,
        facts: Option<FrameFacts>,
    ) -> ([(u64, u32); ARRAYS], bool) {
        // Once a frame: the numbers are counted against the limit here and nowhere else.
        let surface = self.split_surface();
        let ask = PackingAsk {
            sequence_numbers: self.sequence_numbers,
            split: surface.is_some(),
            depth: self.records_depth(),
        };
        let packing = choose_packing(ask, || self.numbers_fit(scene));
        let ring_buffer = &mut self.ring_buffer;
        let write = |offset: u64, bytes: &[u8]| {
            // SAFETY: the packer writes only inside `Ring::slice(fi, ..)`, which lies in frame
            // `fi`'s region of the ring, and frame `fi`'s fence was waited on (this function's
            // contract), so no submission reads that region. The other frame's region, which a
            // submission may still read, is not written.
            unsafe { ring_buffer.write(offset, bytes) }
        };
        let tracking = facts
            .zip(self.partial.as_mut())
            .map(|(facts, partial)| partial.tracking(facts));
        let request = PackRequest {
            ring: &self.ring,
            frame: fi as u32,
            scene,
            glass: self.glass.form(),
            packing,
            // Read only by a split frame, which has a surface.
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

    /// The surface the frame being packed is cut for, when it may be cut: the opaque path is on
    /// (`sequence_numbers`, which the path's start sets and a failed flat pipeline clears), the
    /// frame is the app's own (the retention check's marker, held and copy frames draw as they
    /// did), the flat pipeline exists, stage 1's clamped set draws (a strip is a quad drawn by
    /// its clamped shader), and there is a swapchain to take the extent from.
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

    /// Whether a split frame is drawn with depth: the mode is depth and the swapchain has its
    /// depth framebuffers. Every frame of the depth pass has them, because the mode falls back to
    /// runs when a swapchain's depth targets cannot be made.
    fn records_depth(&self) -> bool {
        self.uses_depth()
            && self
                .swapchain
                .as_ref()
                .is_some_and(|sc| sc.depth_framebuffer(0).is_some())
    }

    /// Whether `scene`'s paint-order numbers fit the depth convention. A frame past
    /// `MAX_DEPTH_SEQUENCE` counts one `DepthSequenceFull` and is packed without numbers (split
    /// in runs when it is split). `choose_packing` calls it once a frame.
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
