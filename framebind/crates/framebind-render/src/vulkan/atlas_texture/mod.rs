//! A glyph-atlas texture (the R8 grey atlas or the RGBA8 color atlas) and
//! its uploads. Uploads go through a host-visible staging buffer and
//! `vkCmdCopyBufferToImage`, recorded at the start of the frame's command
//! buffer, outside the render pass.

use ash::vk;

use super::device::{Gpu, HostBuffer};
use super::swapchain::color_range;
use super::vk_err;
use crate::backend::{Atlas, RenderError};
use crate::staging::staging_size;
use crate::upload_plan::{CopyRegion, UploadPlan};

/// The texture format of each atlas. Vulkan requires both to support
/// sampling and transfer writes on every device.
fn format(atlas: Atlas) -> vk::Format {
    match atlas {
        Atlas::Grey => vk::Format::R8_UNORM,
        // Straight sRGB texels; sampling returns linear values (see color_glyph.wgsl).
        Atlas::Color => vk::Format::R8G8B8A8_SRGB,
    }
}

pub(crate) struct AtlasTexture {
    image: vk::Image,
    memory: vk::DeviceMemory,
    pub view: vk::ImageView,
    pub side: u32,
    /// False until the first upload moves it out of `UNDEFINED`.
    initialized: bool,
}

impl AtlasTexture {
    /// # Safety
    /// `gpu` must be valid.
    pub unsafe fn new(gpu: &Gpu, atlas: Atlas, side: u32) -> Result<Self, RenderError> {
        let format = format(atlas);
        let d = &gpu.device;
        let mut t = Self {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            side,
            initialized: false,
        };
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: side,
                height: side,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: valid device and create infos; on error every handle made so
        // far is destroyed (null handles are ignored) and never used again.
        let made = unsafe {
            (|| {
                t.image = d.create_image(&info, None).map_err(vk_err)?;
                let req = d.get_image_memory_requirements(t.image);
                let type_index = gpu
                    .memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)
                    .or_else(|| {
                        gpu.memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::empty())
                    })
                    .ok_or(RenderError::Unsupported("atlas memory"))?;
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
                // SAFETY: never used by the GPU.
                unsafe { t.destroy(d) };
                Err(e)
            }
        }
    }

    /// Records the copies of `plan` (its regions already written to `staging`), each after the
    /// writes of the one before. A new texture, or one the plan clears, is cleared to zero
    /// first: its memory holds what was there before, and an upload stream counts on zeros
    /// (see [`TextureUpload`](crate::backend::TextureUpload)). It always ends up in
    /// `SHADER_READ_ONLY_OPTIMAL`, even with no regions.
    ///
    /// # Safety
    /// `cmd` must be recording outside a render pass; `staging` must hold the regions' bytes at
    /// their offsets and outlive the submission; and once `initialized` is set, the image is in
    /// `SHADER_READ_ONLY_OPTIMAL` when `cmd` runs (every upload ends there; only `record_wipe`,
    /// before a destroy, leaves another). Before the first upload the barrier's old layout is
    /// `UNDEFINED`, which is valid whatever layout the image is in.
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
        // SAFETY: guaranteed by the caller; `old_layout` is `SHADER_READ_ONLY_OPTIMAL` only once
        // `initialized` is set, when the image is in that layout (the caller's duty), and
        // `UNDEFINED`, valid in any layout, before; barriers bracket every transfer write so
        // sampling in this or later frames sees finished data.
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
                    self.image,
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

    /// Records a clear of the whole texture to zero, then a barrier so the copies that follow
    /// write after it.
    ///
    /// # Safety
    /// `cmd` must be recording outside a render pass, with the texture in
    /// `TRANSFER_DST_OPTIMAL`.
    unsafe fn record_clear(&self, d: &ash::Device, cmd: vk::CommandBuffer) {
        // SAFETY: guaranteed by the caller.
        unsafe {
            let zero = vk::ClearColorValue { float32: [0.0; 4] };
            d.cmd_clear_color_image(
                cmd,
                self.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &zero,
                &[color_range()],
            );
            self.record_write_barrier(d, cmd);
        }
    }

    /// Records a barrier so the clear or the copy that follows writes after those before it.
    ///
    /// # Safety
    /// As for [`AtlasTexture::record_clear`].
    unsafe fn record_write_barrier(&self, d: &ash::Device, cmd: vk::CommandBuffer) {
        let write = (
            vk::PipelineStageFlags::TRANSFER,
            vk::AccessFlags::TRANSFER_WRITE,
        );
        let same = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
        // SAFETY: guaranteed by the caller.
        unsafe { self.barrier(d, cmd, (same, same), write, write) };
    }

    /// # Safety
    /// `cmd` must be recording outside a render pass, and `old` must be `UNDEFINED` or the
    /// image's layout at this point of `cmd`'s execution.
    unsafe fn barrier(
        &self,
        d: &ash::Device,
        cmd: vk::CommandBuffer,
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
            .image(self.image)
            .subresource_range(color_range())];
        // SAFETY: guaranteed by the caller.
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

    /// Whether an upload was recorded into the texture, so it may hold glyph pixels.
    pub fn holds_pixels(&self) -> bool {
        self.initialized
    }

    /// A texture with null handles, for tests of what reads `holds_pixels`. Never destroyed
    /// or recorded into.
    #[cfg(test)]
    pub(super) fn unbacked(holds_pixels: bool) -> Self {
        Self {
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            side: 1,
            initialized: holds_pixels,
        }
    }

    /// Records a clear of the whole texture to zero, so its memory holds no glyph pixels when
    /// it is freed (the driver may hand freed memory to anyone). A texture no upload was
    /// recorded for holds none of the app's pixels and records nothing. The texture is left in
    /// `TRANSFER_DST_OPTIMAL`, to be destroyed.
    ///
    /// # Safety
    /// `cmd` must be recording outside a render pass, and every earlier submission that used
    /// the texture must have finished.
    pub unsafe fn record_wipe(&self, d: &ash::Device, cmd: vk::CommandBuffer) {
        if !self.initialized {
            return;
        }
        // SAFETY: `cmd` is recording outside a render pass and the GPU is done with the
        // texture (caller). `UNDEFINED` as the old layout is valid whatever layout the image
        // is in; the contents it lets the driver discard are replaced by the clear.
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
    /// The GPU must be done with the texture.
    pub unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: guaranteed by the caller; reverse creation order, null
        // handles are ignored.
        unsafe {
            d.destroy_image_view(self.view, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
        }
    }
}

/// The copy of region `r` from staging into the texture.
fn buffer_image_copy(r: &CopyRegion<'_>) -> vk::BufferImageCopy {
    vk::BufferImageCopy {
        buffer_offset: r.offset,
        // 0 = tightly packed rows of `w` texels.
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

/// Makes sure `staging` can hold `bytes`, by the size rule of [`staging_size`]. The old buffer
/// is destroyed, which wipes all of it.
///
/// # Safety
/// The GPU must be done with the current staging buffer.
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
        // SAFETY: guaranteed by the caller.
        unsafe { old.destroy(&gpu.device) };
    }
    Ok(())
}

#[cfg(test)]
mod tests;
