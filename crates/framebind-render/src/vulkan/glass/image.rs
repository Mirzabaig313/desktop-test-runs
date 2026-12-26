//! One image of the glass pass: its memory, a view and a framebuffer for each mip level, and what makes it
//! safe to read.
//!
//! **One layout.** Between passes every mip level is in `SHADER_READ_ONLY_OPTIMAL` ([`REST_LAYOUT`]), from
//! the pass that zeroes the new image on (`passes.rs`, `record_zeroes`): each render pass ends in it. So a
//! barrier never needs to know what an image was last used for.
//!
//! **Two formats over one memory.** The backdrop's draws blend in linear light, as the main pass does, so
//! they write the page through a view of [`DRAWN_FORMAT`]. The shrink, the blurs and the composite work on
//! the encoded values the image holds, whose own format ([`LEVEL_FORMAT`]) has no transfer curve. Only the
//! page has the second view, and it is made with both formats listed where the device takes the list, so
//! that a driver that compresses its images knows that no other view comes.

use std::cell::Cell;

use ash::vk;

use super::super::device::Gpu;
use super::super::vk_err;
use super::passes::RenderPasses;
use crate::backend::RenderError;
use crate::geometry::Size;
use crate::glass::level_size;

/// The format of every image: its bytes are sRGB-encoded colour, read and written as they are.
pub(super) const LEVEL_FORMAT: vk::Format = vk::Format::R8G8B8A8_UNORM;

/// The format of the view the backdrop's draws write the page through: the same bytes, decoded to linear
/// light when read and encoded when written.
pub(super) const DRAWN_FORMAT: vk::Format = vk::Format::R8G8B8A8_SRGB;

/// The layout of every image between passes.
pub(super) const REST_LAYOUT: vk::ImageLayout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;

/// What the pass uses an image for: passes write it and later ones sample it. No transfer: an image is
/// zeroed by a pass too, which leaves a driver free to keep it compressed.
pub(super) const USAGE: vk::ImageUsageFlags = vk::ImageUsageFlags::from_raw(
    vk::ImageUsageFlags::COLOR_ATTACHMENT.as_raw() | vk::ImageUsageFlags::SAMPLED.as_raw(),
);

/// What an image is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ImagePlan {
    pub(super) size: Size,
    /// How many mip levels it has, each half the size of the one before.
    pub(super) mips: u32,
    /// The backdrop is drawn on it, through a view of [`DRAWN_FORMAT`].
    pub(super) drawn: bool,
}

impl ImagePlan {
    /// The flags the image is made with: a view of another format asks for one.
    fn flags(self) -> vk::ImageCreateFlags {
        if self.drawn {
            vk::ImageCreateFlags::MUTABLE_FORMAT
        } else {
            vk::ImageCreateFlags::empty()
        }
    }

    /// The size of mip level `mip`.
    pub(super) fn mip_size(self, mip: u32) -> Size {
        level_size(self.size, mip as u8)
    }
}

/// What the image of `plan` is made from. `list` holds the formats of its views, and is chained for the one
/// image that has two, on a device that takes a list (`lists`). A driver compresses that image only when it
/// knows them; without the list the image is drawn as well, only slower.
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

/// A view of one mip level and the framebuffer over it.
struct Attachment {
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
}

/// An image of the pass.
pub(super) struct GlassImage {
    plan: ImagePlan,
    image: vk::Image,
    memory: vk::DeviceMemory,
    /// Every mip level, which the composite reads.
    whole: vk::ImageView,
    /// One mip level each: what a pass reads and writes.
    mips: Vec<Attachment>,
    /// The page as its draws write it.
    drawn: Option<Attachment>,
    /// No pass has written it: its memory holds what was there before.
    fresh: Cell<bool>,
}

impl GlassImage {
    /// Makes the image of `plan`, with undefined content: a frame zeroes it before anything reads it
    /// (`record_zeroes`). Nothing is left behind on an error.
    ///
    /// # Safety
    /// `gpu` is valid and `passes` were made on it.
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
        // SAFETY: this function's contract; `made` holds no handle.
        match unsafe { made.fill(gpu, passes) } {
            Ok(()) => Ok(made),
            Err(e) => {
                // SAFETY: the image was just made, so no command buffer refers to any part of it.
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
        // SAFETY (whole block): the device is valid (caller) and each create info outlives its call. Each
        // handle is stored as soon as it exists, so an error leaves what was made to `destroy`. The list is
        // chained only on a device that takes it (`Gpu::format_lists`, `image_info`), and holds the two formats the views
        // below have, which are of one compatibility class.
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

    /// A view of the mip levels `mips` in `format`.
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
        // SAFETY: the caller's duties; `format` is the image's own, or the other one of an image made with
        // `MUTABLE_FORMAT` ([`ImagePlan::flags`]).
        unsafe { d.create_image_view(&info, None) }.map_err(vk_err)
    }

    /// Whether it is new, which is told once: the frame that asks zeroes it before anything reads it.
    pub(super) fn take_fresh(&self) -> bool {
        self.fresh.replace(false)
    }

    /// Its size, of mip level 0.
    pub(super) fn size(&self) -> Size {
        self.plan.size
    }

    /// What it was made for.
    pub(super) fn plan(&self) -> ImagePlan {
        self.plan
    }

    /// The view of every mip level.
    pub(super) fn whole(&self) -> vk::ImageView {
        self.whole
    }

    /// The view of mip level `mip` alone. `mip` is one it was made with.
    pub(super) fn mip(&self, mip: u32) -> vk::ImageView {
        self.mips[mip as usize].view
    }

    /// The framebuffer over mip level `mip`, for the passes that write encoded values.
    pub(super) fn framebuffer(&self, mip: u32) -> vk::Framebuffer {
        self.mips[mip as usize].framebuffer
    }

    /// The framebuffer the backdrop's draws write, blending in linear light. `None` for an image no backdrop
    /// is drawn on.
    pub(super) fn drawn(&self) -> Option<vk::Framebuffer> {
        self.drawn.as_ref().map(|drawn| drawn.framebuffer)
    }

    /// The image itself, for tests to read back.
    #[cfg(all(test, target_os = "linux"))]
    pub(in crate::vulkan) fn handle(&self) -> vk::Image {
        self.image
    }

    /// Destroys the framebuffers, the views and the image, and frees its memory.
    ///
    /// # Safety
    /// `d` is the image's device, and every submitted command that refers to any part of the image has
    /// completed.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        #[cfg(all(test, target_os = "linux"))]
        if self.image != vk::Image::null() {
            super::super::headless::count_image(-1);
        }
        // SAFETY: the caller's duty; each framebuffer goes before the view it names, the views before the
        // image, and the image before its memory. Null handles are ignored.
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

/// A framebuffer of `pass` over `view`, of `size` pixels.
///
/// # Safety
/// `d` made `pass` and `view`, `view` is of the format of `pass`'s one attachment and at least `size`.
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
    // SAFETY: the caller's duties; the array outlives the call.
    unsafe { d.create_framebuffer(&info, None) }.map_err(vk_err)
}
