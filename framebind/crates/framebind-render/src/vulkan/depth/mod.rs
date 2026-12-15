//! Depth mode, the depth images and the colour-plus-depth render pass (stage 2).
//!
//! The opaque path keeps paint order by depth where the device can hold a depth image for free:
//! on a tile-based GPU a transient depth attachment lives in tile memory and needs no physical
//! memory when the image comes from a lazily allocated memory type. [`depth_mode`] chooses depth
//! only then; otherwise the packer splits the frame into runs that keep painter's order and no
//! depth image exists. No depth image is ever allocated from a memory type that is not lazily
//! allocated: [`depth_memory_type`] refuses one, and every depth image ([`DepthImage`], the
//! swapchain's and the lab's) allocates from the index it returns.
//!
//! The pass has the swapchain's colour attachment as attachment 0, as today's pass, and a D16
//! depth attachment as attachment 1: cleared to 1.0 on load, not stored. A pipeline made for it
//! is not compatible with today's pass, so the depth groups of `pipelines/groups/mod.rs` are made
//! for it only. One depth image, view and framebuffer exist for each swapchain image, made with
//! the swapchain and destroyed with it, which puts them on the retire path of stage 1
//! (`Swapchain::destroy`). The lab's depth pass (`lab/depth/mod.rs`) is made from the same plan
//! ([`depth_pass_plan_for`]) with the colour attachment ending in the lab pass's layout, and the
//! lab's depth images from the same [`DepthImage`].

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

/// The depth attachment's format: 16 bits, the one a paint-order number's `1 - 2n/65,535` steps
/// fill (`sequence_depth` in `src/pack/opaque/mod.rs`).
pub(super) const DEPTH_FORMAT: vk::Format = vk::Format::D16_UNORM;

/// What the depth attachment is cleared to on load: the far plane, which a depth test of LESS
/// passes for every number of 1 or more.
pub(super) const DEPTH_CLEAR_VALUE: f32 = 1.0;

/// How the opaque path keeps paint order on this device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DepthMode {
    /// A depth image for each swapchain image, from the lazily allocated memory type
    /// `memory_type`: pass A writes interior depth, pass B tests it.
    Depth {
        /// The index of a memory type that has `LAZILY_ALLOCATED` and that a transient D16
        /// image may use.
        memory_type: u32,
    },
    /// No depth image: the packer splits the frame into runs.
    Runs,
}

impl DepthMode {
    /// Whether this is [`DepthMode::Depth`].
    pub(super) fn is_depth(self) -> bool {
        matches!(self, DepthMode::Depth { .. })
    }
}

/// What the app or the lab asks of the mode: the device decides, or runs are forced (the lab key
/// `depth=0`, on a device that has depth).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DepthRequest {
    /// The device decides ([`depth_mode`]).
    Device,
    /// Runs, whatever the device has.
    ForceRuns,
    /// The lab key `depth=1`: the device decides, as with [`DepthRequest::Device`], and a device
    /// that has no depth ignores the key, which the backend counts ([`depth_ignored`]).
    Depth,
}

/// Whether the backend counts one `DepthModeFailed` warning for a depth choice: `request` is
/// [`DepthRequest::Depth`] and the device chose `mode`, which is not depth. A choice of the
/// device's own, or of runs, counts nothing.
pub(super) fn depth_ignored(request: DepthRequest, mode: DepthMode) -> bool {
    request == DepthRequest::Depth && !mode.is_depth()
}

/// The mode of a device with `memory_types` (each type's `VkMemoryPropertyFlags` bits), whose
/// transient D16 image may use the types in `image_type_bits` (its `memoryTypeBits`), and which
/// has or lacks D16 as a depth attachment format (`d16_attachment`). Depth needs both D16 and a
/// lazily allocated type among the image's: a lazy type the image cannot use does not count,
/// because the image's memory must come from it.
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

/// [`depth_mode`], or [`DepthMode::Runs`] when `request` forces runs.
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

/// Whether memory type `index` of `memory_types` has `LAZILY_ALLOCATED`.
pub(super) fn is_lazily_allocated(memory_types: &[u32], index: u32) -> bool {
    let lazily_allocated = vk::MemoryPropertyFlags::LAZILY_ALLOCATED.as_raw();
    memory_types
        .get(index as usize)
        .is_some_and(|flags| flags & lazily_allocated != 0)
}

/// The memory type to allocate a depth image from: `memory_type` when it is lazily allocated
/// (`memory_flags` are the device's types) and the image may use it (`image_type_bits` is the
/// image's `memoryTypeBits`). The one check before a depth allocation, which uses the returned
/// index and no other, so depth memory never comes from a type this refuses: an index past the
/// types, past the 32 bits of the mask, a type that is not lazily allocated and a type the image
/// may not use.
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

/// The colour-plus-depth pass as plain values: attachment 0 the swapchain's colour attachment,
/// attachment 1 the depth attachment, and the pass's one external dependency. A test reads this,
/// and [`create_depth_pass`] makes the pass from it.
#[derive(Clone, Copy, Debug)]
pub(super) struct DepthPassPlan {
    /// Colour, then depth.
    pub(super) attachments: [AttachmentPlan; 2],
    /// From the acquire to the colour and depth writes.
    pub(super) dependency: vk::SubpassDependency,
}

/// The pass for a swapchain of `colour_format`.
pub(super) fn depth_pass_plan(colour_format: vk::Format) -> DepthPassPlan {
    depth_pass_plan_for(AttachmentPlan::colour(
        colour_format,
        vk::ImageLayout::PRESENT_SRC_KHR,
    ))
}

/// The pass whose colour attachment is `colour`: the one creation path of every colour-plus-depth
/// pass, the swapchain's ([`depth_pass_plan`]) and the lab's. A pass made from another colour plan
/// is compatible with the pipelines and the framebuffers made for the swapchain's when the plans
/// differ in the final layout only, which render pass compatibility allows.
pub(super) fn depth_pass_plan_for(colour: AttachmentPlan) -> DepthPassPlan {
    DepthPassPlan {
        attachments: [colour, depth_attachment()],
        dependency: depth_dependency(colour),
    }
}

/// D16, cleared to [`DEPTH_CLEAR_VALUE`] on load and not stored (what pass B reads is only what
/// pass A and pass B wrote in the same pass, so nothing keeps it), in the layout the pass draws
/// in at its end.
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

/// The external dependency: the colour half is `colour`'s own (the acquire semaphore is waited
/// at `COLOR_ATTACHMENT_OUTPUT`), and the early and late fragment-test stages join both sides
/// with `DEPTH_STENCIL_ATTACHMENT_WRITE`. The depth clear happens in the early tests and the
/// depth writes in the late ones. A depth image is reused by the next frame that draws into its
/// swapchain image, whose clear must follow the last frame's writes: the source scope of an
/// external dependency covers the commands submitted earlier on the queue, so the two frames
/// are ordered by it and not by the acquire semaphore, which the submit waits for at
/// `COLOR_ATTACHMENT_OUTPUT` only. The test reads what the writes stored.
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

/// The colour-plus-depth render pass for a swapchain of `colour_format`.
///
/// # Safety
/// `d` must be valid.
pub(super) unsafe fn create_depth_pass(
    d: &ash::Device,
    colour_format: vk::Format,
) -> Result<vk::RenderPass, RenderError> {
    // SAFETY: valid device (caller).
    unsafe { create_depth_pass_from(d, depth_pass_plan(colour_format)) }
}

/// The colour-plus-depth render pass of `plan` ([`depth_pass_plan_for`]).
///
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
    // SAFETY: valid device (caller); the arrays outlive the call.
    unsafe { d.create_render_pass(&info, None) }.map_err(vk_err)
}

/// How many depth images each swapchain image has: one, because a framebuffer is made for each
/// swapchain image and a frame draws into the image it acquired. The depth images of a swapchain
/// are bounded by the swapchain's actual image count (`colour_views.len()` in
/// [`DepthTargets::new`]), which the driver may make larger than the count asked for
/// (`choose_image_count`). [`DepthTargets::new`] takes one image for each view, so the constant
/// is the count of one and not a ratio that could be changed alone.
pub(super) const DEPTH_IMAGES_PER_SWAPCHAIN_IMAGE: usize = 1;

const _: () = assert!(
    DEPTH_IMAGES_PER_SWAPCHAIN_IMAGE == 1,
    "`DepthTargets::fill` makes one image for each colour view"
);

/// How many depth images a swapchain of `swapchain_images` images has. A lazily allocated image
/// has no physical memory behind it, so one for each costs nothing where the mode is chosen.
pub(super) fn depth_image_count(swapchain_images: usize) -> usize {
    swapchain_images.saturating_mul(DEPTH_IMAGES_PER_SWAPCHAIN_IMAGE)
}

/// The colour views that get a depth image, in order: every one, since each swapchain image has
/// [`depth_image_count`] images. [`DepthTargets::new`] makes an image and a framebuffer for each.
fn views_with_depth(colour_views: &[vk::ImageView]) -> &[vk::ImageView] {
    let count = depth_image_count(colour_views.len()).min(colour_views.len());
    &colour_views[..count]
}

/// A depth image of `extent`: D16, `TRANSIENT_ATTACHMENT` (the contents live and die inside
/// the pass) and `DEPTH_STENCIL_ATTACHMENT`, one sample, optimal tiling. Every depth image the
/// backend makes has this create info: the swapchain's ([`DepthTargets`]) and the lab's.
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

/// The device's depth mode under `request`, made once per device. Without a forced choice it
/// makes a transient D16 image of `extent` to read the memory types such an image may use, and
/// destroys it; with runs forced no image is made.
///
/// # Safety
/// `gpu` must be valid.
pub(super) unsafe fn probe_depth_mode(
    gpu: &Gpu,
    extent: vk::Extent2D,
    request: DepthRequest,
) -> Result<DepthMode, RenderError> {
    if request == DepthRequest::ForceRuns {
        // No query of the device: the choice is runs, by the same function that chooses with
        // them.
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
        // SAFETY: valid device (caller); the image is never bound, used or submitted and is
        // destroyed before the call returns.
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

/// The `memoryTypeBits` of a transient D16 image of `extent`, from an image made for the
/// question and destroyed.
///
/// # Safety
/// `d` must be valid.
unsafe fn transient_image_type_bits(
    d: &ash::Device,
    extent: vk::Extent2D,
) -> Result<u32, RenderError> {
    // SAFETY: valid device (caller); the image is queried and destroyed here, never bound.
    unsafe {
        let image = d
            .create_image(&depth_image_info(extent), None)
            .map_err(vk_err)?;
        let bits = d.get_image_memory_requirements(image).memory_type_bits;
        d.destroy_image(image, None);
        Ok(bits)
    }
}

/// The memory a depth image is made from: the type asked for and the device's types, which
/// [`depth_memory_type`] checks against the image.
#[derive(Clone, Copy, Debug)]
pub(super) struct DepthMemory<'a> {
    /// The memory type index asked for.
    pub(super) memory_type: u32,
    /// The property flags of each of the device's memory types.
    pub(super) flags: &'a [u32],
}

impl DepthMemory<'_> {
    /// The index to allocate from for an image whose `memoryTypeBits` are `image_type_bits`: the
    /// type asked for when it is lazily allocated and the image may use it, else an error. The
    /// only way a depth image's memory type is chosen.
    pub(super) fn type_for(self, image_type_bits: u32) -> Result<u32, RenderError> {
        depth_memory_type(self.flags, self.memory_type, image_type_bits)
    }
}

/// A depth image with its memory and view, from lazily allocated memory only. The handles are
/// null until [`DepthImage::create`] makes them, one at a time, so a failed call leaves what was
/// made to [`DepthImage::destroy`], which ignores the null ones.
pub(super) struct DepthImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

impl DepthImage {
    /// An image with no handles.
    pub(super) fn none() -> Self {
        Self {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
        }
    }

    /// The depth view.
    pub(super) fn view(&self) -> vk::ImageView {
        self.view
    }

    /// Makes the image of `extent` ([`depth_image_info`]), its memory from `memory`
    /// ([`DepthMemory::type_for`]: lazily allocated, nothing else) and its view.
    ///
    /// # Safety
    /// `d` is valid, and `self` holds no handle (a fresh [`DepthImage::none`]).
    pub(super) unsafe fn create(
        &mut self,
        d: &ash::Device,
        extent: vk::Extent2D,
        memory: DepthMemory<'_>,
    ) -> Result<(), RenderError> {
        // SAFETY: valid device (caller); each handle is stored as soon as it exists, so a later
        // error leaves it to `destroy`. The memory's type index is what `type_for` returned for
        // this image, so it is lazily allocated and one the image may use.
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

    /// Destroys the view and the image and frees the memory.
    ///
    /// # Safety
    /// Every command that refers to the view or the image has completed execution
    /// (`VUID-vkDestroyImageView-imageView-01026`, `VUID-vkDestroyImage-image-01000`), and so has
    /// every command that uses the memory (`VUID-vkFreeMemory-memory-00677`), and no framebuffer
    /// that names the view is used again.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the caller's duty above; the view, then the image it views, then the memory
        // the image was bound to; null handles are ignored.
        unsafe {
            d.destroy_image_view(self.view, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
        }
        *self = Self::none();
    }
}

/// A framebuffer of the depth `pass` over a colour view and a depth view of `extent`.
///
/// # Safety
/// `d` is valid, `pass` was made by [`create_depth_pass`] or [`create_depth_pass_from`] on it, and
/// both views are of `extent` and of the formats `pass` was made with.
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
    // SAFETY: valid device and a compatible pass and views (caller); `attachments` outlives the
    // call.
    unsafe { d.create_framebuffer(&info, None) }.map_err(vk_err)
}

/// The depth images of one swapchain, and the framebuffers of the depth pass (the swapchain's
/// colour view and the depth view of each image).
pub(super) struct DepthTargets {
    images: Vec<DepthImage>,
    framebuffers: Vec<vk::Framebuffer>,
}

impl DepthTargets {
    /// The depth pass's framebuffer for swapchain image `image`; `None` for an index the
    /// swapchain does not have.
    pub(super) fn framebuffer(&self, image: u32) -> Option<vk::Framebuffer> {
        self.framebuffers.get(image as usize).copied()
    }

    /// One depth image of `extent` for each of `colour_views` ([`depth_image_count`]), each with
    /// memory from type `memory_type`, a view, and a framebuffer of `pass` over its colour view
    /// and the depth view. Nothing is left behind on an error.
    ///
    /// # Safety
    /// `gpu` must be valid, `colour_views` the views of the swapchain's images (of `extent` and
    /// of the format `pass` was made with), and `pass` a pass made by [`create_depth_pass`] on
    /// this device. The caller keeps the swapchain, and so the views, until the returned
    /// targets are destroyed.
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
        // SAFETY: the caller's contract; on an error everything made so far is destroyed by
        // `destroy`, which touches only what was pushed.
        match unsafe { targets.fill(gpu, extent, colour_views, pass, memory_type) } {
            Ok(()) => Ok(targets),
            Err(e) => {
                // SAFETY: the targets were just created: no command buffer refers to any of
                // them, so no submission can be using them.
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
            // SAFETY: the caller's contract.
            unsafe { self.add_image(gpu, extent, colour, (pass, memory)) }?;
        }
        Ok(())
    }

    /// One depth image with its memory, view and framebuffer over `colour`; `pass_and_memory` is
    /// the depth pass and where the image's memory comes from.
    ///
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
        // SAFETY: valid device (caller); the image is pushed whether or not it was made whole,
        // so an error leaves what exists to `destroy`. The framebuffer's pass is compatible with
        // its two views (caller). The image is the swapchain image's own: the next frame to draw
        // into it is ordered after the last one's depth writes by the pass's external dependency
        // (source: the late fragment tests, depth writes), whose first scope covers the earlier
        // submissions on the queue, so no two frames use it at once. The framebuffer is
        // destroyed only by `destroy`, on the retire path of its swapchain.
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

    /// Destroys the framebuffers, views, images and their memory.
    ///
    /// # Safety
    /// The duty of `Swapchain::destroy`, whose retire path calls this with it: every submitted
    /// command that refers to a framebuffer, an image view or an image has completed execution
    /// (`VUID-vkDestroyFramebuffer-framebuffer-00892`, `VUID-vkDestroyImageView-imageView-01026`,
    /// `VUID-vkDestroyImage-image-01000`), and so has every command that uses the memory
    /// (`VUID-vkFreeMemory-memory-00677`). A swapchain is replaced after `vkDeviceWaitIdle`, and
    /// with present fences only after the fences of its own presents signalled
    /// (`PresentFences::retire`).
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the caller's duty above. Every framebuffer goes first, as each names a view;
        // then each image with its view and memory (`DepthImage::destroy`, view, image, memory).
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

/// Begins the depth pass into `framebuffer`, over the whole of `extent`, and sets the viewport and
/// the scissor to it; gives the viewport, which the batches' push constants read. The pass clears
/// both attachments by its load operations, so the begin info carries a clear value for each:
/// the colour `clear` and [`DEPTH_CLEAR_VALUE`].
///
/// # Safety
/// `cmd` is recording outside a render pass. `pass` was made by [`create_depth_pass`] or
/// [`create_depth_pass_from`] and `framebuffer` is a framebuffer of a pass compatible with it, of
/// `extent`: either one of the swapchain's depth framebuffers ([`DepthTargets`]) over the image
/// acquired for this frame, whose submit waits for the acquire semaphore at
/// `COLOR_ATTACHMENT_OUTPUT`, or a lab target's depth framebuffer (`lab/depth/mod.rs`), whose pass
/// `pass` is the lab's depth pass. Both attachments start from `UNDEFINED`, as the pass says
/// (nothing of the image or of the depth image is kept), and the pass's external dependency
/// orders this frame's clears after the last use of the same depth image.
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
    // SAFETY: the caller's duties; the pass is begun first, so `cmd` records inside it when the
    // viewport and the scissor are set, and the clear values cover attachment 0 (colour) and
    // attachment 1 (depth), the two the pass clears.
    unsafe {
        d.cmd_begin_render_pass(cmd, &begin, vk::SubpassContents::INLINE);
        d.cmd_set_viewport(cmd, 0, &[viewport]);
        d.cmd_set_scissor(cmd, 0, &[rect2d(&whole)]);
    }
    viewport
}

/// The whole depth image: one level, one layer, the depth aspect.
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
