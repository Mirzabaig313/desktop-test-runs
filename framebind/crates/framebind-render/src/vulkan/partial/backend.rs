//! Where the backend's own code meets partial redraw: its start and end, and what the recording of a
//! frame asks of it. A build without the crate's `lab` feature has these calls in `no_partial.rs`,
//! where every frame is drawn in full.

use std::time::Instant;

use ash::vk;

use super::{
    PartialRedraw, PassCommands, WARN_DAMAGE_HISTORY_SHORT, WARN_PARTIAL_UNAVAILABLE,
    incremental_present_needs_partial_redraw, partial_redraw_choice,
};
use crate::backend::TextureUpload;
use crate::color::Rgba;
use crate::damage::{FrameFacts, atlas_uploaded};
use crate::frame::PassPlan;
use crate::geometry::Size;
use crate::renderer_config::RendererConfig;
use crate::vulkan::VulkanBackend;
use crate::vulkan::present_region::{PresentRegion, PresentTarget, select_present_region};
use crate::warnings::WARN_STAGE_NEEDS;

impl VulkanBackend {
    /// Starts partial redraw when `config` asks for it ([`partial_redraw_choice`]), and counts one
    /// `RendererStageNeeds` warning for an incremental present asked for without it.
    ///
    /// # Safety
    /// As [`VulkanBackend::start_partial_redraw`].
    pub(in crate::vulkan) unsafe fn start_partial(&mut self, config: &RendererConfig) {
        if incremental_present_needs_partial_redraw(config) {
            self.warn(WARN_STAGE_NEEDS);
        }
        // SAFETY: this function's contract.
        unsafe { self.start_partial_redraw(partial_redraw_choice(config)) };
    }

    /// Makes the partial redraw state when `on` and the render pass that loads can be made;
    /// counts one `PartialRedrawUnavailable` warning when it cannot. The swapchain `init` made
    /// came before the state, so it gets its history here: a new swapchain does the same through
    /// [`Self::start_partial_history`].
    ///
    /// # Safety
    /// `init` has run (the device and the swapchain's format exist), and no command buffer
    /// recorded before this call is still being recorded.
    unsafe fn start_partial_redraw(&mut self, on: bool) {
        if !on {
            return;
        }
        // SAFETY: `init` made the device and the swapchain's format (caller).
        match unsafe { PartialRedraw::new(&self.gpu.device, self.format.format) } {
            Ok(partial) => {
                self.partial = Some(partial);
                self.start_partial_history();
            }
            Err(_) => self.warn(WARN_PARTIAL_UNAVAILABLE),
        }
    }

    /// A swapchain was made, or the surface has none: the tracker forgets its frames, the
    /// swapchain gets a history of unknown images (so every image's first frame is full damage),
    /// and a swapchain of more images than the history reaches back counts one
    /// `DamageHistoryShort` warning. Nothing with the path off.
    pub(in crate::vulkan) fn start_partial_history(&mut self) {
        let images = self
            .swapchain
            .as_ref()
            .map_or(0, |sc| sc.image_count() as usize);
        let Some(partial) = self.partial.as_mut() else {
            return;
        };
        let (history, short) = partial.new_swapchain(images);
        if let Some(sc) = self.swapchain.as_mut() {
            sc.history = history;
        }
        if short {
            self.warn(WARN_DAMAGE_HISTORY_SHORT);
        }
    }

    /// Forgets what partial redraw knows of the screen ([`PartialRedraw::purge`]).
    pub(in crate::vulkan) fn forget_partial(&mut self) {
        if let Some(partial) = self.partial.as_mut() {
            partial.purge();
        }
    }

    /// Destroys the pass that loads: part of the backend's drop. The tracker wipes its hashes as it
    /// drops.
    ///
    /// # Safety
    /// The drop's idle wait succeeded or the device is lost, so no frame that uses the pass is
    /// pending.
    pub(in crate::vulkan) unsafe fn destroy_partial(&mut self) {
        if let Some(mut partial) = self.partial.take() {
            // SAFETY: this function's contract.
            unsafe { partial.destroy(&self.gpu.device) };
        }
    }

    /// A frame starts at `now` ([`PartialRedraw::note_frame_start`]).
    pub(in crate::vulkan) fn partial_frame_starts(&mut self, now: Instant) {
        if let Some(partial) = self.partial.as_mut() {
            partial.note_frame_start(now);
        }
    }

    /// The frame just hashed was presented into `image` ([`PartialRedraw::commit`]).
    pub(in crate::vulkan) fn partial_frame_drawn(&mut self, image: u32) {
        if let (Some(partial), Some(sc)) = (self.partial.as_mut(), self.swapchain.as_mut()) {
            partial.commit(&mut sc.history, image);
        }
    }

    /// The frame was not presented ([`PartialRedraw::fail`]).
    pub(in crate::vulkan) fn partial_frame_failed(&mut self) {
        if let Some(partial) = self.partial.as_mut() {
            partial.fail();
        }
    }

    /// Grows the frame's change by its glass surfaces ([`PartialRedraw::grow`]).
    pub(in crate::vulkan) fn grow_partial(&mut self) {
        if let Some(partial) = self.partial.as_mut() {
            partial.grow(self.glass.form());
        }
    }

    /// Notes the pass of an app frame for the frame report's `damage_pixels`.
    pub(in crate::vulkan) fn note_redrawn(&mut self, commands: &PassCommands) {
        if let Some(partial) = self.partial.as_mut() {
            partial.note_redrawn(commands);
        }
    }

    /// The pass that loads, with partial redraw on.
    pub(in crate::vulkan) fn partial_load_pass(&self) -> Option<vk::RenderPass> {
        self.partial.as_ref().map(PartialRedraw::load_pass)
    }

    /// The region the present of the frame just recorded passes ([`select_present_region`] over
    /// the device, the frame's own damage, the swapchain and the surface's origin).
    pub(in crate::vulkan) fn present_region(&self) -> Option<PresentRegion> {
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
    pub(in crate::vulkan) fn partial_facts(
        &mut self,
        clear: Rgba,
        uploads: &[TextureUpload],
    ) -> Option<FrameFacts> {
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
    pub(in crate::vulkan) fn pass_plan(&self, image: u32, hashed: bool) -> PassPlan {
        let plan = match (&self.partial, &self.swapchain) {
            (Some(partial), Some(sc)) if hashed && sc.image_handle(image).is_some() => {
                partial.plan(&sc.history, image)
            }
            _ => PassPlan::Clear,
        };
        self.frame_layout.pass_plan(plan)
    }
}
