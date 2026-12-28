//! The swapchain with what belongs to each of its images.
//!
//! The "render finished" semaphores are per image, since a present may wait on one until its image
//! is acquired again.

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

/// The sRGB format of the render pass and of every swapchain.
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
    /// The surface's `supportedUsageFlags`.
    #[cfg(any(test, feature = "lab"))]
    pub supported_usage: u32,
    /// Whether the images have `TRANSFER_SRC` usage.
    #[cfg(any(test, feature = "lab"))]
    pub transfer_src: bool,
    /// Listed once, since asking the driver allocates each time.
    #[cfg(any(test, feature = "lab"))]
    images: Vec<vk::Image>,
    /// The frame each image was last drawn with. Empty without partial redraw.
    #[cfg(any(test, feature = "lab"))]
    pub history: ImageHistory,
    /// A present may name a region only under `IDENTITY`.
    #[cfg(any(test, feature = "lab"))]
    pub pre_transform: vk::SurfaceTransformFlagsKHR,
    /// What acquires and presents returned, which tells whether the window was rotated.
    #[cfg(any(test, feature = "lab"))]
    pub present_signal: PresentSignal,
    /// `None` unless the opaque path is in depth mode.
    depth: Option<DepthTargets>,
}

impl Swapchain {
    /// Creates a FIFO swapchain for the surface's current size, or `None` when the surface has no
    /// area. The caller still destroys `old`. With `wants_transfer_src` the images can also be
    /// copied from, if the surface allows it.
    ///
    /// # Safety
    /// `gpu`, `render_pass` (compatible with `format`) and `old` (or null) must be valid.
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
        // The backend does no pre-rotation. With `IDENTITY` the compositor rotates the output.
        let pre_transform = vk::SurfaceTransformFlagsKHR::from_raw(choose_pre_transform(
            caps.supported_transforms.as_raw(),
            caps.current_transform.as_raw(),
        ));
        // Never ask for present scaling here (`VK_EXT_swapchain_maintenance1`). The Linux host owns
        // the surface's `wp_viewport`, and a driver that made its own would end the Wayland
        // connection with `viewport_exists`.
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
        // SAFETY: valid create info (caller).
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
        // SAFETY: `sc.handle` is valid.
        match unsafe { sc.fill(gpu, format.format, render_pass) } {
            Ok(()) => Ok(Some(sc)),
            Err(e) => {
                // SAFETY: no image of the new swapchain was acquired, submitted or presented.
                unsafe { sc.destroy(gpu) };
                Err(e)
            }
        }
    }

    /// Makes the depth images and the depth pass's framebuffers, unless they exist.
    ///
    /// # Safety
    /// `gpu` is the swapchain's device, `depth_pass` was made on it by `create_depth_pass` for the
    /// swapchain's format, and `memory_type` is lazily allocated.
    pub unsafe fn add_depth(
        &mut self,
        gpu: &Gpu,
        depth_pass: vk::RenderPass,
        memory_type: u32,
    ) -> Result<(), RenderError> {
        if self.depth.is_some() {
            return Ok(());
        }
        // SAFETY: the caller's contract. The views have `self.extent` and the pass's format, and
        // `destroy` destroys the targets before them.
        self.depth = Some(unsafe {
            DepthTargets::new(gpu, self.extent, &self.views, depth_pass, memory_type)
        }?);
        Ok(())
    }

    /// The depth pass's framebuffer for image `index`. `None` without depth targets.
    pub fn depth_framebuffer(&self, index: u32) -> Option<vk::Framebuffer> {
        self.depth.as_ref()?.framebuffer(index)
    }

    #[cfg(any(test, feature = "lab"))]
    pub fn image_count(&self) -> u32 {
        u32::try_from(self.framebuffers.len()).unwrap_or(u32::MAX)
    }

    #[cfg(any(test, feature = "lab"))]
    pub fn image_handle(&self, index: u32) -> Option<vk::Image> {
        self.images.get(index as usize).copied()
    }

    /// The swapchain's image `index`, asked from the driver, which allocates. Use
    /// [`Swapchain::image_handle`] in every frame.
    ///
    /// # Safety
    /// `gpu` is the swapchain's device, and the swapchain outlives the use of the image.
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
            // SAFETY: the render pass is compatible with the view's format.
            self.framebuffers
                .push(unsafe { d.create_framebuffer(&fb_info, None) }.map_err(vk_err)?);
            // SAFETY: the device is valid.
            self.render_finished.push(
                unsafe { d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }
                    .map_err(vk_err)?,
            );
        }
        #[cfg(any(test, feature = "lab"))]
        {
            self.images = images;
        }
        Ok(())
    }

    /// # Safety
    /// Every submitted batch that refers to a `render_finished` semaphore, a framebuffer, an image
    /// view or an acquired image has completed (`VUID-vkDestroySemaphore-semaphore-05149`,
    /// `VUID-vkDestroyFramebuffer-framebuffer-00892`, `VUID-vkDestroyImageView-imageView-01026`,
    /// `VUID-vkDestroySwapchainKHR-swapchain-01282`).
    ///
    /// `vkDeviceWaitIdle` covers the queue, but not the presentation engine, which may still hold a
    /// present's semaphore and image. With present fences the caller waits for the fence of every
    /// present. Without them, or when `release_unpresented` failed for an image that was acquired
    /// but never presented, the caller assumes that the presentation engine is done after the
    /// device wait. The specification does not settle that.
    pub unsafe fn destroy(&mut self, gpu: &Gpu) {
        let d = &gpu.device;
        // SAFETY: this function's contract.
        unsafe {
            for s in self.render_finished.drain(..) {
                d.destroy_semaphore(s, None);
            }
            // The depth framebuffers refer to the colour views, so they go first.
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
