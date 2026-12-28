//! The lab's depth pass and depth images.
//!
//! The pipelines of a depth frame are not compatible with the lab's colour-only pass. So in depth
//! mode the lab has a second pass, which differs from the swapchain's depth pass only in the colour
//! attachment's final layout and is compatible with it. The lab is made after the depth mode is
//! chosen, and the mode can only fall back to runs, so every depth frame has a pass.

use ash::vk;

use super::TARGET_FINAL_LAYOUT;
use crate::backend::RenderError;
use crate::draw_plan::FrameLayout;
use crate::vulkan::depth::{
    DepthImage, DepthMemory, DepthMode, DepthPassPlan, create_depth_framebuffer,
    create_depth_pass_from, depth_pass_plan_for, is_lazily_allocated,
};
use crate::vulkan::pipelines::AttachmentPlan;

pub(super) fn lab_depth_pass_plan(format: vk::Format) -> DepthPassPlan {
    depth_pass_plan_for(AttachmentPlan::colour(format, TARGET_FINAL_LAYOUT))
}

/// `None` in runs mode.
pub(super) fn lab_depth_memory(mode: DepthMode, memory_flags: &[u32]) -> Option<u32> {
    match mode {
        DepthMode::Depth { memory_type } if is_lazily_allocated(memory_flags, memory_type) => {
            Some(memory_type)
        }
        DepthMode::Depth { .. } | DepthMode::Runs => None,
    }
}

/// The lab's depth pass, and where the memory of its images comes from.
pub(super) struct LabDepth {
    pub(super) pass: vk::RenderPass,
    memory_type: u32,
    /// Kept, since asking the device allocates.
    memory_flags: Vec<u32>,
}

impl LabDepth {
    /// `None` in runs mode.
    ///
    /// # Safety
    /// `d` is valid, and `format` is the swapchain's.
    pub(super) unsafe fn new(
        d: &ash::Device,
        format: vk::Format,
        mode: DepthMode,
        memory_flags: Vec<u32>,
    ) -> Result<Option<Self>, RenderError> {
        let Some(memory_type) = lab_depth_memory(mode, &memory_flags) else {
            return Ok(None);
        };
        // SAFETY: valid device (caller).
        let pass = unsafe { create_depth_pass_from(d, lab_depth_pass_plan(format)) }?;
        Ok(Some(Self {
            pass,
            memory_type,
            memory_flags,
        }))
    }

    pub(super) fn memory(&self) -> DepthMemory<'_> {
        DepthMemory {
            memory_type: self.memory_type,
            flags: &self.memory_flags,
        }
    }

    /// # Safety
    /// No submission that uses the pass is pending, and no framebuffer of it is used again.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract.
        unsafe { d.destroy_render_pass(self.pass, None) };
        self.pass = vk::RenderPass::null();
    }
}

/// The depth image of a lab target, and the framebuffer over both images.
pub(super) struct TargetDepth {
    /// The lab's depth pass.
    pass: vk::RenderPass,
    image: DepthImage,
    framebuffer: vk::Framebuffer,
}

impl TargetDepth {
    /// # Safety
    /// `depth` was made on `d`. `colour` has `extent` and the swapchain's format, and outlives the
    /// result.
    pub(super) unsafe fn new(
        d: &ash::Device,
        depth: &LabDepth,
        (colour, extent): (vk::ImageView, vk::Extent2D),
    ) -> Result<Self, RenderError> {
        let mut half = Self {
            pass: depth.pass,
            image: DepthImage::none(),
            framebuffer: vk::Framebuffer::null(),
        };
        // SAFETY: this function's contract.
        match unsafe { half.fill(d, depth, (colour, extent)) } {
            Ok(()) => Ok(half),
            Err(e) => {
                // SAFETY: no submission uses the new objects.
                unsafe { half.destroy(d) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// As [`TargetDepth::new`], with no handle in `self`.
    unsafe fn fill(
        &mut self,
        d: &ash::Device,
        depth: &LabDepth,
        (colour, extent): (vk::ImageView, vk::Extent2D),
    ) -> Result<(), RenderError> {
        // SAFETY: valid device, and the image has no handle yet (caller).
        unsafe { self.image.create(d, extent, depth.memory()) }?;
        // SAFETY: both views have the formats of the lab's depth pass.
        self.framebuffer =
            unsafe { create_depth_framebuffer(d, self.pass, (colour, self.image.view()), extent) }?;
        Ok(())
    }

    /// # Safety
    /// No submission that uses the framebuffer or the image is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. The framebuffer goes first, since it names the view.
        unsafe {
            d.destroy_framebuffer(self.framebuffer, None);
            self.image.destroy(d);
        }
        self.framebuffer = vk::Framebuffer::null();
    }

    pub(super) fn lab_pass(&self) -> LabPass {
        LabPass {
            render_pass: self.pass,
            framebuffer: self.framebuffer,
            with_depth: true,
        }
    }
}

/// The render pass of a lab draw and its framebuffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LabPass {
    pub(super) render_pass: vk::RenderPass,
    pub(super) framebuffer: vk::Framebuffer,
    /// Whether the pass has a depth attachment.
    pub(super) with_depth: bool,
}

/// The depth pass if there is one, else the colour-only pass.
pub(super) fn lab_pass_of(
    colour: (vk::RenderPass, vk::Framebuffer),
    depth: Option<LabPass>,
) -> LabPass {
    depth.unwrap_or(LabPass {
        render_pass: colour.0,
        framebuffer: colour.1,
        with_depth: false,
    })
}

/// Whether a target for a frame of `layout` gets a depth image.
pub(super) fn target_wants_depth(layout: FrameLayout, lab_has_depth: bool) -> bool {
    layout == FrameLayout::Depth && lab_has_depth
}

/// Whether a rotation image of the partial check gets a depth image. In runs mode no frame needs
/// one.
pub(super) fn rotation_wants_depth(mode: DepthMode, lab_has_depth: bool) -> bool {
    mode.is_depth() && lab_has_depth
}

#[cfg(test)]
mod tests;
