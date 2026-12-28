//! The calls that [`VulkanBackend`] makes for partial redraw. `no_partial.rs` has them for a build
//! without the `lab` feature.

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
    /// # Safety
    /// As [`VulkanBackend::start_partial_redraw`].
    pub(in crate::vulkan) unsafe fn start_partial(&mut self, config: &RendererConfig) {
        if incremental_present_needs_partial_redraw(config) {
            self.warn(WARN_STAGE_NEEDS);
        }
        // SAFETY: this function's contract.
        unsafe { self.start_partial_redraw(partial_redraw_choice(config)) };
    }

    /// # Safety
    /// `init` has run, and no command buffer is recording.
    unsafe fn start_partial_redraw(&mut self, on: bool) {
        if !on {
            return;
        }
        // SAFETY: `init` made the device (caller).
        match unsafe { PartialRedraw::new(&self.gpu.device, self.format.format) } {
            Ok(partial) => {
                self.partial = Some(partial);
                self.start_partial_history();
            }
            Err(_) => self.warn(WARN_PARTIAL_UNAVAILABLE),
        }
    }

    /// The swapchain was replaced, so its images are unknown and the tracker starts over.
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

    /// [`PartialRedraw::purge`].
    pub(in crate::vulkan) fn forget_partial(&mut self) {
        if let Some(partial) = self.partial.as_mut() {
            partial.purge();
        }
    }

    /// # Safety
    /// No frame that uses the pass is pending.
    pub(in crate::vulkan) unsafe fn destroy_partial(&mut self) {
        if let Some(mut partial) = self.partial.take() {
            // SAFETY: this function's contract.
            unsafe { partial.destroy(&self.gpu.device) };
        }
    }

    /// [`PartialRedraw::note_frame_start`].
    pub(in crate::vulkan) fn partial_frame_starts(&mut self, now: Instant) {
        if let Some(partial) = self.partial.as_mut() {
            partial.note_frame_start(now);
        }
    }

    /// [`PartialRedraw::commit`].
    pub(in crate::vulkan) fn partial_frame_drawn(&mut self, image: u32) {
        if let (Some(partial), Some(sc)) = (self.partial.as_mut(), self.swapchain.as_mut()) {
            partial.commit(&mut sc.history, image);
        }
    }

    /// [`PartialRedraw::fail`].
    pub(in crate::vulkan) fn partial_frame_failed(&mut self) {
        if let Some(partial) = self.partial.as_mut() {
            partial.fail();
        }
    }

    /// [`PartialRedraw::grow`].
    pub(in crate::vulkan) fn grow_partial(&mut self) {
        if let Some(partial) = self.partial.as_mut() {
            partial.grow(self.glass.form());
        }
    }

    /// [`PartialRedraw::note_redrawn`].
    pub(in crate::vulkan) fn note_redrawn(&mut self, commands: &PassCommands) {
        if let Some(partial) = self.partial.as_mut() {
            partial.note_redrawn(commands);
        }
    }

    pub(in crate::vulkan) fn partial_load_pass(&self) -> Option<vk::RenderPass> {
        self.partial.as_ref().map(PartialRedraw::load_pass)
    }

    /// The region for the present of the frame just recorded.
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

    /// [`PartialRedraw::frame_facts`] for the frame about to be packed. Only an atlas upload counts
    /// as a change of its own, since a picture's instance changes with its pixels.
    pub(in crate::vulkan) fn partial_facts(
        &mut self,
        clear: Rgba,
        uploads: &[TextureUpload],
    ) -> Option<FrameFacts> {
        let app_frame = self.retention_frame_kind().runs_lab_passes();
        let partial = self.partial.as_mut()?;
        let sc = self.swapchain.as_ref()?;
        let surface = Size {
            w: sc.extent.width,
            h: sc.extent.height,
        };
        partial.frame_facts(app_frame, surface, clear, atlas_uploaded(uploads))
    }

    /// What the frame in `image` redraws. Everything unless it was hashed.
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
