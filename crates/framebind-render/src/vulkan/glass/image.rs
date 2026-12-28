//! One image of the glass pass, with a view and a framebuffer for each mip level.
//!
//! Between passes every image is in [`REST_LAYOUT`], so no barrier has to know how it was used
//! last.
//!
//! The backdrop is drawn in linear light, as the main pass draws, so the page has a second view in
//! [`DRAWN_FORMAT`]. The shrink, the blur and the composite work on the encoded values.

use std::cell::Cell;

use ash::vk;

use super::super::device::Gpu;
use super::super::vk_err;
use super::passes::RenderPasses;
use crate::backend::RenderError;
use crate::geometry::Size;
use crate::glass::level_size;

/// Holds sRGB-encoded values, read and written as they are.
pub(super) const LEVEL_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// The view that decodes and encodes sRGB, so the page's draws blend in linear light.
pub(super) const DRAWN_FORMAT: vk::Format = vk::Format::R8G8B8A8_SRGB;

/// The layout of every image between passes.
pub(super) const REST_LAYOUT: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;

/// No transfer usage: images are zeroed by a render pass, which lets a driver keep them compressed.
pub(super) const USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw() | vk::ImageUsageFlags::SAMPLED.as_raw(),
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ImagePlan {
    pub(super) size: Size,
    /// Each is half the size of the one before.
    pub(super) mips: u32,
    /// Whether it is the page, with a view of [`DRAWN_FORMAT`].
    pub(super) drawn: bool,
}

impl ImagePlan {
    /// A view of another format needs a flag.
    fn flags(self) -> vk::ImageCreateFlags {
        if self.drawn {
            vk::ImageCreateFlags::MUTABLE_FORMAT
        } else {
            vk::ImageCreateFlags::empty()
        }
    }

    pub(super) fn mip_size(self, mip: u32) -> Size {
        level_size(self.size, mip as u8)
    }
}

/// The page lists the formats of its two views when the device takes such a list (`lists`). Without
/// it the driver may not compress the image.
pub(super) fn image_info<'a>(
    plan: ImagePlan,
    lists: bool,
    list: &'a mut vk::ImageFormatListCreateInfo<'a>,
) -> vk::ImageCreateInfo<'a> {
    let info = vk::ImageCreateInfo::default()
        .flags(plan.flags())
        .image_type(vk::ImageType::TYPE_2D)
        .format(LEVEL_FORMAT)
        .extent(vk::Extent3D {
            width: plan.size.w,
            height: plan.size.h,
            depth: 1,
        })
        .mip_levels(plan.mips)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(USAGE)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    if plan.drawn && lists {
        info.push_next(list)
    } else {
        info
    }
}

/// One mip level.
struct Attachment {
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
}

pub(super) struct GlassImage {
    plan: ImagePlan,
    image: vk::Image,
    memory: vk::DeviceMemory,
    /// Every mip level, for the composite.
    whole: vk::ImageView,
    /// One mip level each.
    mips: Vec<Attachment>,
    /// The view in [`DRAWN_FORMAT`], for the page.
    drawn: Option<Attachment>,
    /// Whether its memory still holds what was there before.
    fresh: Cell<bool>,
}

impl GlassImage {
    /// Makes an image with undefined content, which must be zeroed before it is read
    /// ([`GlassImage::take_fresh`]).
    ///
    /// # Safety
    /// `gpu` is valid, and `passes` were made on it.
    pub(super) unsafe fn new(
        gpu: &Gpu,
        passes: &RenderPasses,
        plan: ImagePlan,
    ) -> Result<GlassImage, RenderError> {
        let mut made = GlassImage {
            plan,
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            whole: vk::ImageView::null(),
            mips: Vec::with_capacity(plan.mips as usize),
            drawn: None,
            fresh: Cell::new(true),
        };
        // SAFETY: this function's contract. `made` holds no handle yet.
        match unsafe { made.fill(gpu, passes) } {
            Ok(()) => Ok(made),
            Err(e) => {
                // SAFETY: no command buffer refers to the new image.
                unsafe { made.destroy(&gpu.device) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// As [`GlassImage::new`], with no handle in `self`.
    unsafe fn fill(&mut self, gpu: &Gpu, passes: &RenderPasses) -> Result<(), RenderError> {
        let d = &gpu.device;
        let plan = self.plan;
        let formats = [LEVEL_FORMAT, DRAWN_FORMAT];
        let mut list = vk::ImageFormatListCreateInfo::default().view_formats(&formats);
        let info = image_info(plan, gpu.format_lists, &mut list);
        // Tests read the images back.
        #[cfg(all(test, target_os = "linux"))]
        let info = info.usage(USAGE | vk::ImageUsageFlags::TRANSFER_SRC);
        #[cfg(all(test, target_os = "linux"))]
        if plan.drawn {
            super::super::headless::note_page_lists(!info.p_next.is_null());
        }
        // SAFETY: valid device (caller), and each create info outlives its call. The format list is
        // chained only when the device takes it.
        unsafe {
            self.image = d.create_image(&info, None).map_err(vk_err)?;
            #[cfg(all(test, target_os = "linux"))]
            super::super::headless::count_image(1);
            let needs = d.get_image_memory_requirements(self.image);
            let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
            let memory_type = gpu
                .memory_type(needs.memory_type_bits, local)
                .ok_or(RenderError::Unsupported("glass image memory"))?;
            let allocate = vk::MemoryAllocateInfo::default()
                .allocation_size(needs.size)
                .memory_type_index(memory_type);
            self.memory = d.allocate_memory(&allocate, None).map_err(vk_err)?;
            #[cfg(all(test, target_os = "linux"))]
            super::super::headless::fill_with_old(gpu, self.memory, needs.size, memory_type);
            d.bind_image_memory(self.image, self.memory, 0)
                .map_err(vk_err)?;
            self.whole = self.view(d, LEVEL_FORMAT, 0..plan.mips)?;
            for mip in 0..plan.mips {
                let view = self.view(d, LEVEL_FORMAT, mip..mip + 1)?;
                self.mips.push(Attachment {
                    view,
                    framebuffer: vk::Framebuffer::null(),
                });
                let framebuffer = framebuffer(d, passes.level(), view, plan.mip_size(mip))?;
                self.mips[mip as usize].framebuffer = framebuffer;
            }
            if plan.drawn {
                let view = self.view(d, DRAWN_FORMAT, 0..1)?;
                let drawn = self.drawn.insert(Attachment {
                    view,
                    framebuffer: vk::Framebuffer::null(),
                });
                drawn.framebuffer = framebuffer(d, passes.page(), view, plan.size)?;
            }
        }
        Ok(())
    }

    /// A view of the levels `mips`.
    ///
    /// # Safety
    /// `d` is the image's device, the image has its memory, and `mips` are levels of it.
    unsafe fn view(
        &self,
        d: &ash::Device,
        format: vk::Format,
        mips: std::ops::Range<u32>,
    ) -> Result<vk::ImageView, RenderError> {
        let info = vk::ImageViewCreateInfo::default()
            .image(self.image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: mips.start,
                level_count: mips.end - mips.start,
                base_array_layer: 0,
                layer_count: 1,
            });
        // SAFETY: this function's contract. `format` is the image's own, or the image has
        // `MUTABLE_FORMAT` ([`ImagePlan::flags`]).
        unsafe { d.create_image_view(&info, None) }.map_err(vk_err)
    }

    /// Whether the image must be zeroed before it is read. True only once.
    pub(super) fn take_fresh(&self) -> bool {
        self.fresh.replace(false)
    }

    /// The size of mip level 0.
    pub(super) fn size(&self) -> Size {
        self.plan.size
    }

    pub(super) fn plan(&self) -> ImagePlan {
        self.plan
    }

    pub(super) fn whole(&self) -> vk::ImageView {
        self.whole
    }

    pub(super) fn mip(&self, mip: u32) -> vk::ImageView {
        self.mips[mip as usize].view
    }

    /// For the passes that write encoded values.
    pub(super) fn framebuffer(&self, mip: u32) -> vk::Framebuffer {
        self.mips[mip as usize].framebuffer
    }

    /// For the page's draws, which blend in linear light. `None` for any other image.
    pub(super) fn drawn(&self) -> Option<vk::Framebuffer> {
        self.drawn.as_ref().map(|drawn| drawn.framebuffer)
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(in crate::vulkan) fn handle(&self) -> vk::Image {
        self.image
    }

    /// # Safety
    /// `d` is the image's device, and every command that uses the image has completed.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        #[cfg(all(test, target_os = "linux"))]
        if self.image != vk::Image::null() {
            super::super::headless::count_image(-1);
        }
        // SAFETY: this function's contract. Null handles are ignored.
        unsafe {
            for Attachment { view, framebuffer } in self.mips.drain(..).chain(self.drawn.take()) {
                d.destroy_framebuffer(framebuffer, None);
                d.destroy_image_view(view, None);
            }
            d.destroy_image_view(self.whole, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
        }
        self.whole = vk::ImageView::null();
        self.image = vk::Image::null();
        self.memory = vk::DeviceMemory::null();
    }
}

/// # Safety
/// `d` made `pass` and `view`. The view has the format of the pass's attachment and at least
/// `size`.
unsafe fn framebuffer(
    d: &ash::Device,
    pass: vk::RenderPass,
    view: vk::ImageView,
    size: Size,
) -> Result<vk::Framebuffer, RenderError> {
    let attachments = [view];
    let info = vk::FramebufferCreateInfo::default()
        .render_pass(pass)
        .attachments(&attachments)
        .width(size.w)
        .height(size.h)
        .layers(1);
    // SAFETY: this function's contract.
    unsafe { d.create_framebuffer(&info, None) }.map_err(vk_err)
}
