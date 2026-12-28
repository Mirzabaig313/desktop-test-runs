//! The texture of a glyph atlas and its uploads, which are copied from staging before the frame's
//! render pass.

use ash::vk;

use super::device::{Gpu, HostBuffer};
use super::swapchain::color_range;
use super::vk_err;
use crate::backend::{Atlas, RenderError};
use crate::staging::staging_size;
use crate::upload_plan::{CopyRegion, UploadPlan};

/// Every Vulkan device can sample both formats and copy into them.
fn format(atlas: Atlas) -> vk::Format {
    match atlas {
        Atlas::Grey => vk::Format::R8_UNORM,
        // Sampling returns linear values.
        Atlas::Color => vk::Format::R8G8B8A8_SRGB,
    }
}

pub(crate) struct AtlasTexture {
    pub image: SampledImage,
    pub side: u32,
    /// False until the first upload moves it out of `UNDEFINED`.
    initialized: bool,
}

impl AtlasTexture {
    /// # Safety
    /// `gpu` must be valid.
    pub unsafe fn new(gpu: &Gpu, atlas: Atlas, side: u32) -> Result<Self, RenderError> {
        // SAFETY: `gpu` is valid (caller).
        let image = unsafe { SampledImage::new(gpu, format(atlas), [side, side]) }?;
        Ok(Self {
            image,
            side,
            initialized: false,
        })
    }

    /// Records the uploads of `plan`. A new texture is cleared to zero first. The texture ends in
    /// `SHADER_READ_ONLY_OPTIMAL`, also when there is nothing to copy.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, and `staging` holds the regions' bytes and
    /// outlives the submission. If `initialized` is set, the image is in `SHADER_READ_ONLY_OPTIMAL`
    /// when `cmd` runs. Every upload leaves it there.
    pub unsafe fn record_uploads(
        &mut self,
        d: &ash::Device,
        cmd: vk::CommandBuffer,
        staging: vk::Buffer,
        plan: &UploadPlan<'_>,
    ) {
        if plan.regions.is_empty() && self.initialized && !plan.clear {
            return;
        }
        let (old_layout, src_stage) = if self.initialized {
            (
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
            )
        } else {
            (
                vk::ImageLayout::UNDEFINED,
                vk::PipelineStageFlags::TOP_OF_PIPE,
            )
        };
        // SAFETY: this function's contract. `UNDEFINED` is valid for an image in any layout.
        unsafe {
            self.barrier(
                d,
                cmd,
                (old_layout, vk::ImageLayout::TRANSFER_DST_OPTIMAL),
                (src_stage, vk::AccessFlags::empty()),
                (
                    vk::PipelineStageFlags::TRANSFER,
                    vk::AccessFlags::TRANSFER_WRITE,
                ),
            );
            if plan.clear || !self.initialized {
                self.record_clear(d, cmd);
            }
            for (i, regions) in plan.copies().enumerate() {
                if i > 0 {
                    self.record_write_barrier(d, cmd);
                }
                let copies: Vec<_> = regions.iter().map(buffer_image_copy).collect();
                d.cmd_copy_buffer_to_image(
                    cmd,
                    staging,
                    self.image.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &copies,
                );
            }
            self.barrier(
                d,
                cmd,
                (
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                ),
                (
                    vk::PipelineStageFlags::TRANSFER,
                    vk::AccessFlags::TRANSFER_WRITE,
                ),
                (
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::AccessFlags::SHADER_READ,
                ),
            );
        }
        self.initialized = true;
    }

    /// Clears the texture to zero, before any copy that follows.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, and the texture is in `TRANSFER_DST_OPTIMAL`.
    unsafe fn record_clear(&self, d: &ash::Device, cmd: vk::CommandBuffer) {
        // SAFETY: this function's contract.
        unsafe {
            clear_image(d, cmd, self.image.image);
            self.record_write_barrier(d, cmd);
        }
    }

    /// Orders the writes that follow after those before.
    ///
    /// # Safety
    /// As [`AtlasTexture::record_clear`].
    unsafe fn record_write_barrier(&self, d: &ash::Device, cmd: vk::CommandBuffer) {
        let write = (
            vk::PipelineStageFlags::TRANSFER,
            vk::AccessFlags::TRANSFER_WRITE,
        );
        let same = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        // SAFETY: this function's contract.
        unsafe { self.barrier(d, cmd, (same, same), write, write) };
    }

    /// # Safety
    /// `cmd` is recording outside a render pass, and the first layout is `UNDEFINED` or the image's
    /// at this point.
    unsafe fn barrier(
        &self,
        d: &ash::Device,
        cmd: vk::CommandBuffer,
        layouts: (vk::ImageLayout, vk::ImageLayout),
        src: (vk::PipelineStageFlags, vk::AccessFlags),
        dst: (vk::PipelineStageFlags, vk::AccessFlags),
    ) {
        // SAFETY: this function's contract.
        unsafe { image_barrier(d, cmd, self.image.image, layouts, src, dst) };
    }

    /// Whether an upload was recorded, so the texture may hold glyphs.
    pub fn holds_pixels(&self) -> bool {
        self.initialized
    }

    /// A texture without a device, which must not be recorded into or destroyed.
    #[cfg(test)]
    pub(super) fn unbacked(holds_pixels: bool) -> Self {
        Self {
            image: SampledImage::null(),
            side: 1,
            initialized: holds_pixels,
        }
    }

    /// Clears a texture that holds pixels before it is freed, since the driver may hand its memory
    /// to anyone. The texture is left in `TRANSFER_DST_OPTIMAL`.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, and no earlier submission still uses the texture.
    pub unsafe fn record_wipe(&self, d: &ash::Device, cmd: vk::CommandBuffer) {
        if !self.initialized {
            return;
        }
        // SAFETY: this function's contract. `UNDEFINED` is valid for an image in any layout, and
        // the clear replaces the contents it discards.
        unsafe {
            self.barrier(
                d,
                cmd,
                (
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                ),
                (
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::AccessFlags::empty(),
                ),
                (
                    vk::PipelineStageFlags::TRANSFER,
                    vk::AccessFlags::TRANSFER_WRITE,
                ),
            );
            self.record_clear(d, cmd);
        }
    }

    /// # Safety
    /// The GPU is done with the texture.
    pub unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract.
        unsafe { self.image.destroy(d) };
    }
}

/// A 2D colour image that can be sampled and copied into, with its memory and view.
pub(super) struct SampledImage {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

impl SampledImage {
    fn null() -> Self {
        Self {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
        }
    }

    /// The image starts in `UNDEFINED`.
    ///
    /// # Safety
    /// `gpu` must be valid.
    pub(super) unsafe fn new(
        gpu: &Gpu,
        format: vk::Format,
        [width, height]: [u32; 2],
    ) -> Result<Self, RenderError> {
        let d = &gpu.device;
        let mut t = Self::null();
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: valid device (caller). Null handles are ignored when `t` is destroyed.
        let made = unsafe {
            (|| {
                t.image = d.create_image(&info, None).map_err(vk_err)?;
                let req = d.get_image_memory_requirements(t.image);
                let type_index = gpu
                    .memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)
                    .or_else(|| {
                        gpu.memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::empty())
                    })
                    .ok_or(RenderError::Unsupported("texture memory"))?;
                let alloc = vk::MemoryAllocateInfo::default()
                    .allocation_size(req.size)
                    .memory_type_index(type_index);
                t.memory = d.allocate_memory(&alloc, None).map_err(vk_err)?;
                d.bind_image_memory(t.image, t.memory, 0).map_err(vk_err)?;
                let view = vk::ImageViewCreateInfo::default()
                    .image(t.image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(format)
                    .subresource_range(color_range());
                t.view = d.create_image_view(&view, None).map_err(vk_err)?;
                Ok(())
            })()
        };
        match made {
            Ok(()) => Ok(t),
            Err(e) => {
                // SAFETY: the GPU never used it.
                unsafe { t.destroy(d) };
                Err(e)
            }
        }
    }

    /// # Safety
    /// The GPU is done with the image.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. Null handles are ignored.
        unsafe {
            d.destroy_image_view(self.view, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
        }
    }
}

/// # Safety
/// `cmd` is recording outside a render pass, and `old` is `UNDEFINED` or the image's layout at this
/// point.
pub(super) unsafe fn image_barrier(
    d: &ash::Device,
    cmd: vk::CommandBuffer,
    image: vk::Image,
    (old, new): (vk::ImageLayout, vk::ImageLayout),
    (src_stage, src_access): (vk::PipelineStageFlags, vk::AccessFlags),
    (dst_stage, dst_access): (vk::PipelineStageFlags, vk::AccessFlags),
) {
    let barrier = [vk::ImageMemoryBarrier::default()
        .old_layout(old)
        .new_layout(new)
        .src_access_mask(src_access)
        .dst_access_mask(dst_access)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(color_range())];
    // SAFETY: this function's contract.
    unsafe {
        d.cmd_pipeline_barrier(
            cmd,
            src_stage,
            dst_stage,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &barrier,
        );
    }
}

/// Clears `image` to zero.
///
/// # Safety
/// `cmd` is recording outside a render pass, and `image` is in `TRANSFER_DST_OPTIMAL`.
pub(super) unsafe fn clear_image(d: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image) {
    let zero = vk::ClearColorValue { float32: [0.0; 4] };
    // SAFETY: this function's contract.
    unsafe {
        d.cmd_clear_color_image(
            cmd,
            image,
            vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            &zero,
            &[color_range()],
        );
    }
}

pub(super) fn buffer_image_copy(r: &CopyRegion<'_>) -> vk::BufferImageCopy {
    vk::BufferImageCopy {
        buffer_offset: r.offset,
        // Tightly packed.
        buffer_row_length: 0,
        buffer_image_height: 0,
        image_subresource: vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        },
        image_offset: vk::Offset3D {
            x: r.x as i32,
            y: r.y as i32,
            z: 0,
        },
        image_extent: vk::Extent3D {
            width: r.w,
            height: r.h,
            depth: 1,
        },
    }
}

/// Makes sure `staging` can hold `bytes`, by the rule of [`staging_size`]. An old buffer is wiped
/// and destroyed.
///
/// # Safety
/// The GPU is done with the staging buffer.
pub(crate) unsafe fn ensure_staging(
    gpu: &Gpu,
    staging: &mut Option<HostBuffer>,
    bytes: u64,
    shrink: bool,
) -> Result<(), RenderError> {
    let current = staging.as_ref().map(|buffer| buffer.size);
    let Some(size) = staging_size(bytes, current, shrink) else {
        return Ok(());
    };
    let fresh = HostBuffer::new(gpu, size, vk::BufferUsageFlags::TRANSFER_SRC)?;
    if let Some(mut old) = staging.replace(fresh) {
        // SAFETY: this function's contract.
        unsafe { old.destroy(&gpu.device) };
    }
    Ok(())
}

#[cfg(test)]
mod tests;
