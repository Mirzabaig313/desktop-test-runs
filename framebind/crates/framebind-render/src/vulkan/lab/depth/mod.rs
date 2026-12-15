//! The lab's depth: the colour-plus-depth pass and the depth image of a lab target.
//!
//! With the opaque path in depth mode every app frame is a depth frame, whose pipelines are made
//! for the depth pass and are not compatible with the lab's colour-only pass. In that mode the lab
//! has a second pass ([`LabDepth`]), made with the lab and destroyed with it. It is built from the
//! same plan as the swapchain's depth pass (`depth_pass_plan_for`) and differs from it only in the
//! colour attachment's final layout, which is the lab pass's (`COLOR_ATTACHMENT_OPTIMAL`), so the
//! depth pipelines and the production depth framebuffers are compatible with it.
//!
//! The lab is made after the depth mode is chosen (`VulkanBackend::new` starts the opaque path
//! first) and the mode only ever moves from depth to runs afterwards, so a lab in depth mode
//! always has its depth pass, and a depth frame always has a pass to be drawn with. The lab's own
//! skips of a depth frame without a depth pass are defensive (see `draw_plan::lab_passes_run`).
//!
//! A lab target that draws a depth frame has a [`TargetDepth`]: a D16 image from the lazily
//! allocated memory type only (`DepthImage::create`, the swapchain's own creation path), its
//! view, and a framebuffer of the lab's depth pass over the target's colour view and that view.
//! It is made and freed with the target. The depth attachment is not stored, so no pixel of the
//! frame is ever in it, and the image's memory comes from the lazily allocated type only. In
//! runs mode there is no depth pass and no depth image: the lab draws every frame
//! in its colour-only pass.

use ash::vk;

use super::TARGET_FINAL_LAYOUT;
use crate::backend::RenderError;
use crate::draw_plan::FrameLayout;
use crate::vulkan::depth::{
    DepthImage, DepthMemory, DepthMode, DepthPassPlan, create_depth_framebuffer,
    create_depth_pass_from, depth_pass_plan_for, is_lazily_allocated,
};
use crate::vulkan::pipelines::AttachmentPlan;

/// The lab's colour-plus-depth pass as plain values: the swapchain's depth pass with the colour
/// attachment ending in the lab pass's layout.
pub(super) fn lab_depth_pass_plan(format: vk::Format) -> DepthPassPlan {
    depth_pass_plan_for(AttachmentPlan::colour(format, TARGET_FINAL_LAYOUT))
}

/// The memory type the lab's depth images come from: the depth mode's own, and only when it is
/// lazily allocated on this device (`memory_flags`). `None` for runs mode, so the lab has no
/// depth.
pub(super) fn lab_depth_memory(mode: DepthMode, memory_flags: &[u32]) -> Option<u32> {
    match mode {
        DepthMode::Depth { memory_type } if is_lazily_allocated(memory_flags, memory_type) => {
            Some(memory_type)
        }
        DepthMode::Depth { .. } | DepthMode::Runs => None,
    }
}

/// What the lab keeps of depth: its colour-plus-depth pass, and where its images' memory comes
/// from.
pub(super) struct LabDepth {
    pub(super) pass: vk::RenderPass,
    memory_type: u32,
    /// The device's memory types, read once so that a lab frame allocates nothing for them.
    memory_flags: Vec<u32>,
}

impl LabDepth {
    /// The lab's depth for `mode` on a device with `memory_flags`: `None` unless the mode is
    /// depth with a lazily allocated type ([`lab_depth_memory`]).
    ///
    /// # Safety
    /// `d` is valid and `format` is the swapchain's.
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

    /// Where a lab depth image's memory comes from.
    pub(super) fn memory(&self) -> DepthMemory<'_> {
        DepthMemory {
            memory_type: self.memory_type,
            flags: &self.memory_flags,
        }
    }

    /// Destroys the pass.
    ///
    /// # Safety
    /// No submission that uses the pass is pending, and every framebuffer made for it was
    /// destroyed or is never used again.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the caller's duty above.
        unsafe { d.destroy_render_pass(self.pass, None) };
        self.pass = vk::RenderPass::null();
    }
}

/// The depth half of a lab target: the depth image and the framebuffer over the target's colour
/// view and it, for the lab's depth pass.
pub(super) struct TargetDepth {
    /// The lab's depth pass the framebuffer was made for.
    pass: vk::RenderPass,
    image: DepthImage,
    framebuffer: vk::Framebuffer,
}

impl TargetDepth {
    /// Makes the image and the framebuffer of `depth`'s pass over `colour`. An error destroys
    /// what was made.
    ///
    /// # Safety
    /// `d` is the device `depth` was made on, and `colour` is a view of `extent` in the
    /// swapchain's format that is not destroyed before the returned half.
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
        // SAFETY: the caller's duties.
        match unsafe { half.fill(d, depth, (colour, extent)) } {
            Ok(()) => Ok(half),
            Err(e) => {
                // SAFETY: the half was just made, so no submission uses it.
                unsafe { half.destroy(d) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// As [`TargetDepth::new`], with `self` holding no handle.
    unsafe fn fill(
        &mut self,
        d: &ash::Device,
        depth: &LabDepth,
        (colour, extent): (vk::ImageView, vk::Extent2D),
    ) -> Result<(), RenderError> {
        // SAFETY: valid device and an empty image (caller); a handle left by an error is destroyed
        // by `new`.
        unsafe { self.image.create(d, extent, depth.memory()) }?;
        // SAFETY: the pass is the lab's depth pass (`self.pass`), compatible with the two views.
        self.framebuffer =
            unsafe { create_depth_framebuffer(d, self.pass, (colour, self.image.view()), extent) }?;
        Ok(())
    }

    /// Destroys the framebuffer, then the image.
    ///
    /// # Safety
    /// No submission that uses the framebuffer or the image is pending.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the caller's duty above; the framebuffer first, as it names the view.
        unsafe {
            d.destroy_framebuffer(self.framebuffer, None);
            self.image.destroy(d);
        }
        self.framebuffer = vk::Framebuffer::null();
    }

    /// The pass a depth frame is drawn with into this half.
    pub(super) fn lab_pass(&self) -> LabPass {
        LabPass {
            render_pass: self.pass,
            framebuffer: self.framebuffer,
            with_depth: true,
        }
    }
}

/// The render pass a lab draw begins, and the framebuffer it draws into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LabPass {
    pub(super) render_pass: vk::RenderPass,
    pub(super) framebuffer: vk::Framebuffer,
    /// Whether the pass has a depth attachment: it clears depth as well as colour.
    pub(super) with_depth: bool,
}

/// The pass of a target whose colour-only pass and framebuffer are `colour` and whose depth half
/// draws with `depth`: the depth pass when the target has a depth half, else the colour-only pass.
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

/// Whether a lab target for a frame of `layout` gets a depth half: only for a depth frame, and
/// only when the lab has a depth pass.
pub(super) fn target_wants_depth(layout: FrameLayout, lab_has_depth: bool) -> bool {
    layout == FrameLayout::Depth && lab_has_depth
}

/// Whether a rotation image of the partial check gets a depth half: only while the depth mode is
/// depth (the mode can fall back to runs when a later swapchain's depth images fail, and then no
/// frame is a depth frame) and the lab has a depth pass to draw it with.
pub(super) fn rotation_wants_depth(mode: DepthMode, lab_has_depth: bool) -> bool {
    mode.is_depth() && lab_has_depth
}

#[cfg(test)]
mod tests;
