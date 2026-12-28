//! The opaque path's depth images and the render pass that uses them.
//!
//! A tile-based GPU keeps a transient depth attachment in tile memory, so an image from a lazily
//! allocated memory type costs no memory. Depth is chosen only then ([`depth_mode`]). Otherwise the
//! packer splits the frame into runs, and there is no depth image.
//!
//! The pass draws into the swapchain's colour attachment and a D16 one that is cleared to 1.0 and
//! not stored. It is not compatible with the colour-only pass, so it has pipelines of its own.

use ash::vk;

use super::device::Gpu;
use super::frame::full_viewport;
use super::partial::rect2d;
use super::pipelines::AttachmentPlan;
use super::select::find_memory_type;
use super::vk_err;
use crate::backend::RenderError;
use crate::clip::PixelRect;
use crate::color::{Rgba, to_linear_premul};

/// Each paint-order number has a depth of its own in 16 bits (`sequence_depth` in
/// `src/pack/opaque/mod.rs`).
pub(super) const DEPTH_FORMAT: vk::Format = vk::Format::D16_UNORM;

/// The far plane. Every number from 1 on passes a LESS test against it.
pub(super) const DEPTH_CLEAR_VALUE: f32 = 1.0;

/// How the opaque path keeps paint order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DepthMode {
    /// Pass A writes the depth of the interiors, and pass B tests against it.
    Depth {
        /// A lazily allocated type that a transient D16 image can use.
        memory_type: u32,
    },
    /// The packer splits the frame into runs that are drawn in paint order.
    Runs,
}

impl DepthMode {
    pub(super) fn is_depth(self) -> bool {
        matches!(self, DepthMode::Depth { .. })
    }
}

/// What the lab asks of the mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DepthRequest {
    /// The device decides ([`depth_mode`]).
    Device,
    /// Runs, whatever the device has (the lab key `depth=0`).
    ForceRuns,
    /// As [`DepthRequest::Device`], with a warning when the device has no depth (the lab key
    /// `depth=1`).
    Depth,
}

/// Whether depth was asked for but the device has none.
pub(super) fn depth_ignored(request: DepthRequest, mode: DepthMode) -> bool {
    request == DepthRequest::Depth && !mode.is_depth()
}

/// The mode of a device. `memory_types` are the `VkMemoryPropertyFlags` of each type,
/// `image_type_bits` the `memoryTypeBits` of a transient D16 image, and `d16_attachment` is whether
/// D16 can be a depth attachment.
pub(super) fn depth_mode(
    memory_types: &[u32],
    image_type_bits: u32,
    d16_attachment: bool,
) -> DepthMode {
    if !d16_attachment {
        return DepthMode::Runs;
    }
    let lazily_allocated = vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw();
    match find_memory_type(image_type_bits, memory_types, lazily_allocated) {
        Some(memory_type) => DepthMode::Depth { memory_type },
        None => DepthMode::Runs,
    }
}

/// [`depth_mode`], unless `request` forces runs.
pub(super) fn choose_depth_mode(
    request: DepthRequest,
    memory_types: &[u32],
    image_type_bits: u32,
    d16_attachment: bool,
) -> DepthMode {
    match request {
        DepthRequest::ForceRuns => DepthMode::Runs,
        DepthRequest::Device | DepthRequest::Depth => {
            depth_mode(memory_types, image_type_bits, d16_attachment)
        }
    }
}

pub(super) fn is_lazily_allocated(memory_types: &[u32], index: u32) -> bool {
    let lazily_allocated = vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw();
    memory_types
        .get(index as usize)
        .is_some_and(|flags| flags & lazily_allocated != 0)
}

/// `memory_type`, when it is lazily allocated and the image can use it. Every depth allocation goes
/// through this check, so depth never costs real memory.
pub(super) fn depth_memory_type(
    memory_flags: &[u32],
    memory_type: u32,
    image_type_bits: u32,
) -> Result<u32, RenderError> {
    let allowed = 1u32
        .checked_shl(memory_type)
        .is_some_and(|bit| image_type_bits & bit != 0);
    if allowed && is_lazily_allocated(memory_flags, memory_type) {
        Ok(memory_type)
    } else {
        Err(RenderError::Unsupported("lazily allocated memory"))
    }
}

/// The render pass with colour and depth, as plain values.
#[derive(Clone, Copy, Debug)]
pub(super) struct DepthPassPlan {
    /// Colour, then depth.
    pub(super) attachments: [AttachmentPlan; 2],
    pub(super) dependency: vk::SubpassDependency,
}

/// The pass that draws into a swapchain of `colour_format`.
pub(super) fn depth_pass_plan(colour_format: vk::Format) -> DepthPassPlan {
    depth_pass_plan_for(AttachmentPlan::colour(
        colour_format,
        vk::ImageLayout::PRESENT_SRC_KHR,
    ))
}

/// The pass with `colour` as its first attachment. Passes that differ only in the final layout
/// share pipelines and framebuffers.
pub(super) fn depth_pass_plan_for(colour: AttachmentPlan) -> DepthPassPlan {
    DepthPassPlan {
        attachments: [colour, depth_attachment()],
        dependency: depth_dependency(colour),
    }
}

/// Not stored, since only the pass itself reads the depth.
fn depth_attachment() -> AttachmentPlan {
    AttachmentPlan {
        format: DEPTH_FORMAT,
        samples: vk::SampleCountFlags::TYPE_1,
        load_op: vk::AttachmentLoadOp::CLEAR,
        store_op: vk::AttachmentStoreOp::DONT_CARE,
        stencil_load_op: vk::AttachmentLoadOp::DONT_CARE,
        stencil_store_op: vk::AttachmentStoreOp::DONT_CARE,
        initial_layout: vk::ImageLayout::UNDEFINED,
        final_layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
    }
}

/// The colour half waits for the acquire semaphore at `COLOR_ATTACHMENT_OUTPUT`. The depth half
/// makes this frame's clear wait for the depth writes of the last frame that used the same depth
/// image, which the semaphore does not cover. The clear happens in the early fragment tests and the
/// writes in the late ones.
fn depth_dependency(colour: AttachmentPlan) -> vk::SubpassDependency {
    let colour = colour.dependency();
    let tests =
        vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS;
    vk::SubpassDependency {
        src_stage_mask: colour.src_stage_mask | tests,
        dst_stage_mask: colour.dst_stage_mask | tests,
        src_access_mask: colour.src_access_mask | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
        dst_access_mask: colour.dst_access_mask
            | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE
            | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_READ,
        ..colour
    }
}

/// # Safety
/// `d` must be valid.
pub(super) unsafe fn create_depth_pass(
    d: &ash::Device,
    colour_format: vk::Format,
) -> Result<vk::RenderPass, RenderError> {
    // SAFETY: valid device (caller).
    unsafe { create_depth_pass_from(d, depth_pass_plan(colour_format)) }
}

/// # Safety
/// `d` must be valid.
pub(super) unsafe fn create_depth_pass_from(
    d: &ash::Device,
    plan: DepthPassPlan,
) -> Result<vk::RenderPass, RenderError> {
    let attachments = plan.attachments.map(AttachmentPlan::description);
    let colour = [vk::AttachmentReference {
        attachment: 0,
        layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    }];
    let depth = vk::AttachmentReference {
        attachment: 1,
        layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
    };
    let subpasses = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&colour)
        .depth_stencil_attachment(&depth)];
    let deps = [plan.dependency];
    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachments)
        .subpasses(&subpasses)
        .dependencies(&deps);
    // SAFETY: valid device (caller).
    unsafe { d.create_render_pass(&info, None) }.map_err(vk_err)
}

/// A frame draws into the depth image of the swapchain image it acquired.
pub(super) const DEPTH_IMAGES_PER_SWAPCHAIN_IMAGE: usize = 1;

const _: () = assert!(
    DEPTH_IMAGES_PER_SWAPCHAIN_IMAGE == 1,
    "`DepthTargets::fill` makes one image for each colour view"
);

pub(super) fn depth_image_count(swapchain_images: usize) -> usize {
    swapchain_images.saturating_mul(DEPTH_IMAGES_PER_SWAPCHAIN_IMAGE)
}

/// The colour views that get a depth image, which is all of them.
fn views_with_depth(colour_views: &[vk::ImageView]) -> &[vk::ImageView] {
    let count = depth_image_count(colour_views.len()).min(colour_views.len());
    &colour_views[..count]
}

/// The create info of every depth image. `TRANSIENT_ATTACHMENT` allows lazily allocated memory.
pub(super) fn depth_image_info(extent: vk::Extent2D) -> vk::ImageCreateInfo<'static> {
    vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(DEPTH_FORMAT)
        .extent(vk::Extent3D {
            width: extent.width,
            height: extent.height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(
            vk::ImageUsageFlags::TRANSIENT_ATTACHMENT
                | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
        )
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
}

/// Asks the device for its depth mode.
///
/// # Safety
/// `gpu` must be valid.
pub(super) unsafe fn probe_depth_mode(
    gpu: &Gpu,
    extent: vk::Extent2D,
    request: DepthRequest,
) -> Result<DepthMode, RenderError> {
    if request == DepthRequest::ForceRuns {
        return Ok(choose_depth_mode(request, &[], 0, false));
    }
    // SAFETY: valid instance and physical device (caller).
    let features = unsafe {
        gpu.instance
            .get_physical_device_format_properties(gpu.physical, DEPTH_FORMAT)
    }
    .optimal_tiling_features;
    let d16_attachment = features.contains(vk::FormatFeatureFlags::DEPTH_STENCIL_ATTACHMENT);
    let bits = if d16_attachment {
        // SAFETY: valid device (caller).
        unsafe { transient_image_type_bits(&gpu.device, extent) }?
    } else {
        0
    };
    Ok(choose_depth_mode(
        request,
        &gpu.memory_flags(),
        bits,
        d16_attachment,
    ))
}

/// The `memoryTypeBits` of a transient D16 image, from an image made only to ask.
///
/// # Safety
/// `d` must be valid.
unsafe fn transient_image_type_bits(
    d: &ash::Device,
    extent: vk::Extent2D,
) -> Result<u32, RenderError> {
    // SAFETY: valid device (caller). The image is never bound or used.
    unsafe {
        let image = d
            .create_image(&depth_image_info(extent), None)
            .map_err(vk_err)?;
        let bits = d.get_image_memory_requirements(image).memory_type_bits;
        d.destroy_image(image, None);
        Ok(bits)
    }
}

/// Where the memory of a depth image comes from.
#[derive(Clone, Copy, Debug)]
pub(super) struct DepthMemory<'a> {
    pub(super) memory_type: u32,
    /// The property flags of each of the device's memory types.
    pub(super) flags: &'a [u32],
}

impl DepthMemory<'_> {
    /// The type to allocate from, or an error when it does not suit the image
    /// ([`depth_memory_type`]).
    pub(super) fn type_for(self, image_type_bits: u32) -> Result<u32, RenderError> {
        depth_memory_type(self.flags, self.memory_type, image_type_bits)
    }
}

/// A depth image with its memory and view. Null handles are allowed, so an image that was made only
/// in part can be destroyed.
pub(super) struct DepthImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

impl DepthImage {
    pub(super) fn none() -> Self {
        Self {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
        }
    }

    pub(super) fn view(&self) -> vk::ImageView {
        self.view
    }

    /// Makes the image, its memory and its view. After an error, [`DepthImage::destroy`] frees what
    /// was made.
    ///
    /// # Safety
    /// `d` is valid, and `self` is a fresh [`DepthImage::none`].
    pub(super) unsafe fn create(
        &mut self,
        d: &ash::Device,
        extent: vk::Extent2D,
        memory: DepthMemory<'_>,
    ) -> Result<(), RenderError> {
        // SAFETY: valid device (caller). `type_for` returned a memory type that the image can use.
        unsafe {
            self.image = d
                .create_image(&depth_image_info(extent), None)
                .map_err(vk_err)?;
            let requirements = d.get_image_memory_requirements(self.image);
            let memory_type = memory.type_for(requirements.memory_type_bits)?;
            let allocate = vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .memory_type_index(memory_type);
            self.memory = d.allocate_memory(&allocate, None).map_err(vk_err)?;
            d.bind_image_memory(self.image, self.memory, 0)
                .map_err(vk_err)?;
            let view_info = vk::ImageViewCreateInfo::default()
                .image(self.image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(DEPTH_FORMAT)
                .subresource_range(depth_range());
            self.view = d.create_image_view(&view_info, None).map_err(vk_err)?;
        }
        Ok(())
    }

    /// # Safety
    /// Every command that uses the view, the image or its memory has completed
    /// (`VUID-vkDestroyImageView-imageView-01026`, `VUID-vkDestroyImage-image-01000`,
    /// `VUID-vkFreeMemory-memory-00677`), and no framebuffer with the view is used again.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. Null handles are ignored.
        unsafe {
            d.destroy_image_view(self.view, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
        }
        *self = Self::none();
    }
}

/// # Safety
/// `d` is valid, `pass` was made on it by [`create_depth_pass`] or [`create_depth_pass_from`], and
/// both views have `extent` and the formats of `pass`.
pub(super) unsafe fn create_depth_framebuffer(
    d: &ash::Device,
    pass: vk::RenderPass,
    (colour, depth): (vk::ImageView, vk::ImageView),
    extent: vk::Extent2D,
) -> Result<vk::Framebuffer, RenderError> {
    let attachments = [colour, depth];
    let info = vk::FramebufferCreateInfo::default()
        .render_pass(pass)
        .attachments(&attachments)
        .width(extent.width)
        .height(extent.height)
        .layers(1);
    // SAFETY: valid device, and the views match the pass (caller).
    unsafe { d.create_framebuffer(&info, None) }.map_err(vk_err)
}

/// The depth images of a swapchain and the framebuffers of the depth pass.
pub(super) struct DepthTargets {
    images: Vec<DepthImage>,
    framebuffers: Vec<vk::Framebuffer>,
}

impl DepthTargets {
    /// The framebuffer for swapchain image `image`.
    pub(super) fn framebuffer(&self, image: u32) -> Option<vk::Framebuffer> {
        self.framebuffers.get(image as usize).copied()
    }

    /// Makes a depth image and a framebuffer for each of `colour_views`.
    ///
    /// # Safety
    /// `gpu` is valid, and `pass` was made on it by [`create_depth_pass`]. `colour_views` are the
    /// swapchain's, of `extent` and of the pass's format, and they outlive the targets.
    pub(super) unsafe fn new(
        gpu: &Gpu,
        extent: vk::Extent2D,
        colour_views: &[vk::ImageView],
        pass: vk::RenderPass,
        memory_type: u32,
    ) -> Result<Self, RenderError> {
        let mut targets = Self {
            images: Vec::new(),
            framebuffers: Vec::new(),
        };
        // SAFETY: this function's contract.
        match unsafe { targets.fill(gpu, extent, colour_views, pass, memory_type) } {
            Ok(()) => Ok(targets),
            Err(e) => {
                // SAFETY: no command refers to the new targets.
                unsafe { targets.destroy(&gpu.device) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// As [`Self::new`].
    unsafe fn fill(
        &mut self,
        gpu: &Gpu,
        extent: vk::Extent2D,
        colour_views: &[vk::ImageView],
        pass: vk::RenderPass,
        memory_type: u32,
    ) -> Result<(), RenderError> {
        let flags = gpu.memory_flags();
        let memory = DepthMemory {
            memory_type,
            flags: &flags,
        };
        for &colour in views_with_depth(colour_views) {
            // SAFETY: this function's contract.
            unsafe { self.add_image(gpu, extent, colour, (pass, memory)) }?;
        }
        Ok(())
    }

    /// # Safety
    /// As [`Self::new`].
    unsafe fn add_image(
        &mut self,
        gpu: &Gpu,
        extent: vk::Extent2D,
        colour: vk::ImageView,
        pass_and_memory: (vk::RenderPass, DepthMemory<'_>),
    ) -> Result<(), RenderError> {
        let (pass, memory) = pass_and_memory;
        let d = &gpu.device;
        let mut image = DepthImage::none();
        // The image is pushed even when it was made only in part, so that `destroy` finds it.
        // SAFETY: this function's contract.
        let framebuffer = unsafe {
            let made = image.create(d, extent, memory);
            let view = image.view();
            self.images.push(image);
            made?;
            create_depth_framebuffer(d, pass, (colour, view), extent)?
        };
        self.framebuffers.push(framebuffer);
        Ok(())
    }

    /// # Safety
    /// As `Swapchain::destroy`: every command that uses a framebuffer, a view, an image or its
    /// memory has completed.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. The framebuffers go first, since they refer to the
        // views.
        unsafe {
            for framebuffer in self.framebuffers.drain(..) {
                d.destroy_framebuffer(framebuffer, None);
            }
            for mut image in self.images.drain(..) {
                image.destroy(d);
            }
        }
    }
}

/// Begins the depth pass over the whole framebuffer and sets the viewport, which it returns, and
/// the scissor.
///
/// # Safety
/// `cmd` is recording outside a render pass. The pass was made by [`create_depth_pass`] or
/// [`create_depth_pass_from`], and the framebuffer has `extent` and suits the pass. For a swapchain
/// image, the submit waits for the acquire semaphore at `COLOR_ATTACHMENT_OUTPUT`.
pub(super) unsafe fn begin_depth_pass(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    target: (vk::RenderPass, vk::Framebuffer),
    (extent, clear): (vk::Extent2D, Rgba),
) -> vk::Viewport {
    let clear_values = [
        vk::ClearValue {
            color: vk::ClearColorValue {
                float32: to_linear_premul(clear),
            },
        },
        vk::ClearValue {
            depth_stencil: vk::ClearDepthStencilValue {
                depth: DEPTH_CLEAR_VALUE,
                stencil: 0,
            },
        },
    ];
    let whole = PixelRect {
        x: 0,
        y: 0,
        w: extent.width,
        h: extent.height,
    };
    let begin = vk::RenderPassBeginInfo::default()
        .render_pass(target.0)
        .framebuffer(target.1)
        .render_area(rect2d(&whole))
        .clear_values(&clear_values);
    let viewport = full_viewport(extent);
    // SAFETY: this function's contract. The pass clears both attachments, and there is a clear
    // value for each.
    unsafe {
        d.cmd_begin_render_pass(cmd, &begin, vk::SubpassContents::INLINE);
        d.cmd_set_viewport(cmd, 0, &[viewport]);
        d.cmd_set_scissor(cmd, 0, &[rect2d(&whole)]);
    }
    viewport
}

fn depth_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::DEPTH,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    }
}

#[cfg(test)]
mod tests;
