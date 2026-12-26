//! Swapchain, its image views and framebuffers, and one "render finished"
//! semaphore per image (a present may still be waiting on the semaphore of
//! an image until that image is acquired again).

use ash::vk;

use super::depth::DepthTargets;
use super::device::Gpu;
#[cfg(any(test, feature = "lab"))]
use super::partial::ImageHistory;
#[cfg(any(test, feature = "lab"))]
use super::present_region::PresentSignal;
use super::select::{
    choose_composite_alpha, choose_extent, choose_format, choose_image_count, choose_image_usage,
    choose_pre_transform,
};
use super::vk_err;
use crate::backend::RenderError;
use crate::geometry::Size;

/// The sRGB format the render pass and every swapchain use.
///
/// # Safety
/// `gpu` must be valid.
pub(crate) unsafe fn surface_format(gpu: &Gpu) -> Result<vk::SurfaceFormatKHR, RenderError> {
    // SAFETY: valid physical device and surface (caller).
    let formats = unsafe {
        gpu.surface_fn
            .get_physical_device_surface_formats(gpu.physical, gpu.surface)
    }
    .map_err(vk_err)?;
    let raw: Vec<(i32, i32)> = formats
        .iter()
        .map(|f| (f.format.as_raw(), f.color_space.as_raw()))
        .collect();
    #[cfg(all(test, target_os = "linux"))]
    let raw = super::headless::with_srgb_format(raw);
    let (format, space) =
        choose_format(&raw).ok_or(RenderError::Unsupported("srgb swapchain format"))?;
    Ok(vk::SurfaceFormatKHR {
        format: vk::Format::from_raw(format),
        color_space: vk::ColorSpaceKHR::from_raw(space),
    })
}

pub(crate) struct Swapchain {
    pub handle: vk::SwapchainKHR,
    pub extent: vk::Extent2D,
    views: Vec<vk::ImageView>,
    pub framebuffers: Vec<vk::Framebuffer>,
    pub render_finished: Vec<vk::Semaphore>,
    /// The surface's `supportedUsageFlags` when the swapchain was made, as a number.
    #[cfg(any(test, feature = "lab"))]
    pub supported_usage: u32,
    /// Whether the images have `TRANSFER_SRC` usage: only when the lab's retention check asked
    /// for it and the surface allows it.
    #[cfg(any(test, feature = "lab"))]
    pub transfer_src: bool,
    /// The swapchain's images, listed once when it was made: the partial redraw path needs an
    /// image's handle in every frame, and the driver's list allocates on each call.
    #[cfg(any(test, feature = "lab"))]
    images: Vec<vk::Image>,
    /// The frame each image was last drawn with, for partial redraw. Empty with the path off,
    /// and made again with each swapchain, so a new swapchain starts with every image unknown
    /// (`PartialRedraw::new_swapchain`).
    #[cfg(any(test, feature = "lab"))]
    pub history: ImageHistory,
    /// The pre-transform the swapchain was made with ([`choose_pre_transform`]). An incremental
    /// present passes a region only under `IDENTITY` (`present_region::select_present_region`).
    #[cfg(any(test, feature = "lab"))]
    pub pre_transform: vk::SurfaceTransformFlagsKHR,
    /// What this swapchain's acquires and presents returned, which is how a rotation of the
    /// window shows. A new swapchain starts with none, so its first present passes no region.
    #[cfg(any(test, feature = "lab"))]
    pub present_signal: PresentSignal,
    /// The depth images, views and the depth pass's framebuffers, one for each image; `None`
    /// unless the opaque path is in depth mode ([`Swapchain::add_depth`]). They live and die with
    /// the swapchain and are destroyed on its retire path ([`Swapchain::destroy`]).
    depth: Option<DepthTargets>,
}

impl Swapchain {
    /// Creates a FIFO swapchain for the surface's current size, retiring
    /// `old` (the caller still destroys `old`). `Ok(None)` when the surface
    /// has no area (e.g. while the window is being torn down). The images are used as colour
    /// attachments, and also as transfer sources when `wants_transfer_src` is set and the
    /// surface allows it (the lab's retention check); with it unset the swapchain is made as it
    /// always was.
    ///
    /// # Safety
    /// `gpu`, `render_pass` (compatible with `format`) and `old` (or null)
    /// must be valid.
    pub unsafe fn new(
        gpu: &Gpu,
        format: vk::SurfaceFormatKHR,
        render_pass: vk::RenderPass,
        wanted: Size,
        old: vk::SwapchainKHR,
        wants_transfer_src: bool,
    ) -> Result<Option<Self>, RenderError> {
        // SAFETY: valid physical device and surface (caller).
        let caps = unsafe {
            gpu.surface_fn
                .get_physical_device_surface_capabilities(gpu.physical, gpu.surface)
        }
        .map_err(vk_err)?;
        let (w, h) = choose_extent(
            (caps.current_extent.width, caps.current_extent.height),
            (caps.min_image_extent.width, caps.min_image_extent.height),
            (caps.max_image_extent.width, caps.max_image_extent.height),
            wanted,
        );
        if w == 0 || h == 0 {
            return Ok(None);
        }
        let extent = vk::Extent2D {
            width: w,
            height: h,
        };
        let alpha = choose_composite_alpha(caps.supported_composite_alpha.as_raw())
            .ok_or(RenderError::Unsupported("composite alpha"))?;
        let supported_usage = caps.supported_usage_flags.as_raw();
        let usage = choose_image_usage(wants_transfer_src, supported_usage);
        // The backend does no pre-rotation: prefer IDENTITY so the compositor
        // rotates our upright output.
        let pre_transform = vk::SurfaceTransformFlagsKHR::from_raw(choose_pre_transform(
            caps.supported_transforms.as_raw(),
            caps.current_transform.as_raw(),
        ));
        // Nothing is chained onto this create info, and never a request for present scaling
        // (`VK_EXT_swapchain_maintenance1`): on Wayland the Linux host owns the surface's
        // `wp_viewport`, and a WSI that made its own for present scaling would end the
        // connection with `viewport_exists`. Mesa's Wayland WSI makes none and reports no
        // present scaling; `tests.rs` holds this file to it.
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(gpu.surface)
            .min_image_count(choose_image_count(
                caps.min_image_count,
                caps.max_image_count,
            ))
            .image_format(format.format)
            .image_color_space(format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::from_raw(usage.flags))
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(pre_transform)
            .composite_alpha(vk::CompositeAlphaFlagsKHR::from_raw(alpha))
            .present_mode(vk::PresentModeKHR::FIFO)
            .clipped(true)
            .old_swapchain(old);
        // SAFETY: valid create info (caller guarantees the handles).
        let handle = unsafe { gpu.swapchain_fn.create_swapchain(&info, None) }.map_err(vk_err)?;
        let mut sc = Self {
            handle,
            extent,
            views: Vec::new(),
            framebuffers: Vec::new(),
            render_finished: Vec::new(),
            #[cfg(any(test, feature = "lab"))]
            supported_usage,
            #[cfg(any(test, feature = "lab"))]
            transfer_src: usage.transfer_src,
            #[cfg(any(test, feature = "lab"))]
            images: Vec::new(),
            #[cfg(any(test, feature = "lab"))]
            history: ImageHistory::default(),
            #[cfg(any(test, feature = "lab"))]
            pre_transform,
            #[cfg(any(test, feature = "lab"))]
            present_signal: PresentSignal::default(),
            depth: None,
        };
        // SAFETY: `sc.handle` is valid; on error everything made so far is
        // destroyed by `sc.destroy` (it only touches what was pushed).
        match unsafe { sc.fill(gpu, format.format, render_pass) } {
            Ok(()) => Ok(Some(sc)),
            Err(e) => {
                // SAFETY: the swapchain was just created: none of its images was acquired,
                // submitted or presented.
                unsafe { sc.destroy(gpu) };
                Err(e)
            }
        }
    }

    /// Makes the depth images and the depth pass's framebuffers for the swapchain's images, from
    /// the lazily allocated memory type `memory_type`; nothing when they exist already.
    ///
    /// # Safety
    /// `gpu` is the swapchain's device, `depth_pass` was made by `create_depth_pass` for the
    /// swapchain's format on it, and `memory_type` is lazily allocated (`DepthTargets::new`
    /// refuses a type that is not). Nothing is recorded or submitted against the swapchain's
    /// framebuffers that this call replaces: it only adds.
    pub unsafe fn add_depth(
        &mut self,
        gpu: &Gpu,
        depth_pass: vk::RenderPass,
        memory_type: u32,
    ) -> Result<(), RenderError> {
        if self.depth.is_some() {
            return Ok(());
        }
        // SAFETY: the caller's contract; the views are this swapchain's, of `self.extent` and of
        // the format `depth_pass` was made with, and they outlive the targets: `destroy` takes
        // the targets first.
        self.depth = Some(unsafe {
            DepthTargets::new(gpu, self.extent, &self.views, depth_pass, memory_type)
        }?);
        Ok(())
    }

    /// The depth pass's framebuffer for image `index`; `None` when the swapchain has no depth
    /// targets (the opaque path is not in depth mode) or no such image.
    pub fn depth_framebuffer(&self, index: u32) -> Option<vk::Framebuffer> {
        self.depth.as_ref()?.framebuffer(index)
    }

    /// How many images the swapchain has.
    #[cfg(any(test, feature = "lab"))]
    pub fn image_count(&self) -> u32 {
        u32::try_from(self.framebuffers.len()).unwrap_or(u32::MAX)
    }

    /// The handle of image `index`, from the list made with the swapchain: no call to the driver
    /// and no allocation. `None` for an index the swapchain does not have.
    #[cfg(any(test, feature = "lab"))]
    pub fn image_handle(&self, index: u32) -> Option<vk::Image> {
        self.images.get(index as usize).copied()
    }

    /// The swapchain's image `index`, for the lab's retention check, which copies or holds one:
    /// `Ok(None)` when the driver's list has no such index, an error when the list cannot be had.
    /// Asks the driver for the list each time: it runs a few times for each check, which can
    /// pay for an allocation. [`Swapchain::image_handle`] reads the list made with the
    /// swapchain instead, for a path that runs in every frame.
    ///
    /// # Safety
    /// `gpu` is the swapchain's device and the swapchain is not destroyed while the image is
    /// used.
    #[cfg(any(test, feature = "lab"))]
    pub unsafe fn image(&self, gpu: &Gpu, index: u32) -> Result<Option<vk::Image>, vk::Result> {
        // SAFETY: valid swapchain (caller).
        let images = unsafe { gpu.swapchain_fn.get_swapchain_images(self.handle) }?;
        Ok(images.get(index as usize).copied())
    }

    /// # Safety
    /// `self.handle` and `render_pass` must be valid.
    unsafe fn fill(
        &mut self,
        gpu: &Gpu,
        format: vk::Format,
        render_pass: vk::RenderPass,
    ) -> Result<(), RenderError> {
        let d = &gpu.device;
        // SAFETY: valid swapchain (caller).
        let images =
            unsafe { gpu.swapchain_fn.get_swapchain_images(self.handle) }.map_err(vk_err)?;
        for &image in &images {
            let view_info = vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(color_range());
            // SAFETY: `image` belongs to this swapchain.
            self.views
                .push(unsafe { d.create_image_view(&view_info, None) }.map_err(vk_err)?);
            let attachments = [*self.views.last().expect("just pushed")];
            let fb_info = vk::FramebufferCreateInfo::default()
                .render_pass(render_pass)
                .attachments(&attachments)
                .width(self.extent.width)
                .height(self.extent.height)
                .layers(1);
            // SAFETY: render pass is compatible with the view's format.
            self.framebuffers
                .push(unsafe { d.create_framebuffer(&fb_info, None) }.map_err(vk_err)?);
            // SAFETY: plain object creation on a valid device.
            self.render_finished.push(
                unsafe { d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                    .map_err(vk_err)?,
            );
        }
        // Kept as the driver gave them: the list the loop read is the one that is stored, so
        // listing the images costs no allocation the swapchain did not already make.
        #[cfg(any(test, feature = "lab"))]
        {
            self.images = images;
        }
        Ok(())
    }

    /// # Safety
    /// As the Vulkan specification gives it: every submitted batch that refers to a
    /// `render_finished` semaphore has completed execution
    /// (`VUID-vkDestroySemaphore-semaphore-05149`), every submitted command that refers to a
    /// framebuffer or an image view has completed execution
    /// (`VUID-vkDestroyFramebuffer-framebuffer-00892`, `VUID-vkDestroyImageView-imageView-01026`;
    /// the depth images, their views, framebuffers and memory are destroyed on the same
    /// condition, `DepthTargets::destroy`), and every use of a presentable image acquired from
    /// the swapchain has completed execution (`VUID-vkDestroySwapchainKHR-swapchain-01282`).
    ///
    /// The callers that ran frames (`recreate_swapchain` and the backend's drop) meet the
    /// queue half with `vkDeviceWaitIdle`, which waits for every queue command that accepts a
    /// fence (`vkQueueSubmit`, even with a null fence). `vkQueuePresentKHR` accepts one only
    /// through a present fence of the swapchain maintenance extension. Two cases:
    ///
    /// - **With present fences** (`VulkanBackend::present_fences` is `Some`): every present of
    ///   this swapchain carried a fence, and the caller destroys it only after each of those
    ///   fences signalled (`PresentFences`), so the presentation engine is done with the
    ///   swapchain's images and the semaphores its presents waited on. An image acquired by a
    ///   frame whose submit failed had its acquire semaphore consumed and was then put back
    ///   (`vkReleaseSwapchainImagesEXT`), before the swapchain or the semaphore is destroyed,
    ///   when every step of `release_unpresented` succeeded (the empty batch, its wait and the
    ///   release). When a step failed (`AcquiredImageReleaseFailed` counted), destroying after
    ///   such a frame rests on the same assumption as the case without fences, below.
    /// - **Without present fences** (the extension is off, or a present of this swapchain went
    ///   without a fence): the device wait does not prove the presentation engine is done with a
    ///   present's wait semaphore or its image, and the caller assumes it is, which the
    ///   specification does not settle. An image acquired by a frame whose submit failed is never
    ///   presented, and the acquire's pending signal on that frame's `image_available`
    ///   semaphore is in the same state: destroying after such a frame relies on the same
    ///   assumption.
    ///
    /// `Swapchain::new`'s call after a failed `fill` needs no wait: nothing was acquired,
    /// submitted or presented.
    pub unsafe fn destroy(&mut self, gpu: &Gpu) {
        let d = &gpu.device;
        // SAFETY: the caller's duty above, in reverse creation order. With present fences the
        // fences the caller waited for cover the presents; without them the semaphores and
        // images a present still holds, and an image acquired but never presented, rest on the
        // assumption stated there.
        unsafe {
            for s in self.render_finished.drain(..) {
                d.destroy_semaphore(s, None);
            }
            // The depth framebuffers refer to the colour views destroyed below, so they go
            // first; the duty is the same as for the colour framebuffers (`DepthTargets::destroy`).
            if let Some(mut depth) = self.depth.take() {
                depth.destroy(d);
            }
            for fb in self.framebuffers.drain(..) {
                d.destroy_framebuffer(fb, None);
            }
            for v in self.views.drain(..) {
                d.destroy_image_view(v, None);
            }
            gpu.swapchain_fn.destroy_swapchain(self.handle, None);
        }
        self.handle = vk::SwapchainKHR::null();
        // The images went with the swapchain.
        #[cfg(any(test, feature = "lab"))]
        self.images.clear();
    }
}

pub(crate) fn color_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    }
}
