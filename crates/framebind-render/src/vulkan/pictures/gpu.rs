//! The Vulkan calls behind [`PictureGpu`].

use ash::vk;

use super::super::atlas_texture::{SampledImage, clear_image, image_barrier};
use super::super::device::Gpu;
use super::super::pipelines::Pipelines;
use super::super::purge::submit_and_wait;
use super::super::{Frame, WAIT_TIMEOUT_NS, vk_err};
use super::{PICTURE_DESCRIPTOR_SETS, PictureGpu};
use crate::backend::RenderError;

/// The texture of a picture slot.
pub(in crate::vulkan) struct SlotTexture(SampledImage);

/// What the picture calls need of the backend.
pub(super) struct VulkanPictureOps<'a> {
    pub(super) gpu: &'a Gpu,
    pub(super) pipelines: &'a Pipelines,
    pub(super) frames: &'a [Frame],
    /// The frame's command buffer, or that of its glass pass, which runs first. For a one-off clear
    /// it is frame 0's.
    pub(super) cmd: vk::CommandBuffer,
    /// The frame's staging buffer. Null outside a frame.
    pub(super) staging: vk::Buffer,
}

impl PictureGpu for VulkanPictureOps<'_> {
    type Texture = SlotTexture;

    unsafe fn create(
        &mut self,
        size: [u32; 2],
        format: vk::Format,
        set: vk::DescriptorSet,
    ) -> Result<SlotTexture, vk::Result> {
        // SAFETY: the device lives as long as the backend.
        let image = unsafe { SampledImage::new(self.gpu, format, size) }.map_err(|e| match e {
            RenderError::Device(raw) => vk::Result::from_raw(raw),
            _ => vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        })?;
        // SAFETY: no pending command buffer binds `set` (caller), and the view was just made on
        // this device.
        unsafe {
            self.pipelines
                .write_texture_set(&self.gpu.device, set, image.view)
        };
        Ok(SlotTexture(image))
    }

    unsafe fn record_copy(
        &mut self,
        texture: &SlotTexture,
        [width, height]: [u32; 2],
        offset: u64,
    ) {
        let d = &self.gpu.device;
        let image = texture.0.image;
        let copy = [vk::BufferImageCopy {
            buffer_offset: offset,
            // Tightly packed.
            buffer_row_length: 0,
            buffer_image_height: 0,
            image_subresource: vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            },
            image_offset: vk::Offset3D::default(),
            image_extent: vk::Extent3D {
                width,
                height,
                depth: 1,
            },
        }];
        let write = (
            vk::PipelineStageFlags::TRANSFER,
            vk::AccessFlags::TRANSFER_WRITE,
        );
        // SAFETY: `cmd` is recording outside a render pass, and the staging buffer holds the pixels
        // (caller). The image is new, so `UNDEFINED` is its layout. The second barrier makes the
        // copy visible to every fragment shader after it.
        unsafe {
            image_barrier(
                d,
                self.cmd,
                image,
                (
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                ),
                (
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    vk::AccessFlags::empty(),
                ),
                write,
            );
            d.cmd_copy_buffer_to_image(
                self.cmd,
                self.staging,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &copy,
            );
            image_barrier(
                d,
                self.cmd,
                image,
                (
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                ),
                write,
                (
                    vk::PipelineStageFlags::FRAGMENT_SHADER,
                    vk::AccessFlags::SHADER_READ,
                ),
            );
        }
    }

    unsafe fn record_clear(&mut self, texture: &SlotTexture) {
        // SAFETY: `cmd` is recording outside a render pass (caller).
        unsafe { record_texture_clear(&self.gpu.device, self.cmd, texture) };
    }

    unsafe fn clear_now(
        &mut self,
        textures: &mut dyn Iterator<Item = &SlotTexture>,
    ) -> Result<(), vk::Result> {
        let d = &self.gpu.device;
        // SAFETY: the device is idle (caller), so frame 0's `cmd` is not pending. Its pool has
        // `RESET_COMMAND_BUFFER`.
        unsafe {
            submit_and_wait(self.gpu, self.cmd, |cmd| {
                for texture in textures {
                    record_texture_clear(d, cmd, texture);
                }
            })
        }
    }

    unsafe fn destroy(&mut self, mut texture: SlotTexture) {
        // SAFETY: no submission uses the texture (caller).
        unsafe { texture.0.destroy(&self.gpu.device) };
    }

    fn wait_frame(&mut self, frame: usize) -> Result<(), vk::Result> {
        let fence = self.frames[frame].in_flight;
        // SAFETY: the fence belongs to this device and outlives the wait.
        unsafe {
            self.gpu
                .device
                .wait_for_fences(&[fence], true, WAIT_TIMEOUT_NS)
        }
    }
}

/// The barrier scopes of a clear. It waits for every fragment shader that samples the texture,
/// those of an earlier frame included. A read leaves nothing to make visible, so the first access
/// mask is empty.
pub(super) const fn clear_scopes() -> [(vk::PipelineStageFlags, vk::AccessFlags); 2] {
    [
        (
            vk::PipelineStageFlags::FRAGMENT_SHADER,
            vk::AccessFlags::empty(),
        ),
        (
            vk::PipelineStageFlags::TRANSFER,
            vk::AccessFlags::TRANSFER_WRITE,
        ),
    ]
}

/// Records a clear of `texture` to zero. The texture is left in `TRANSFER_DST_OPTIMAL`, to be
/// destroyed.
///
/// # Safety
/// `cmd` is recording outside a render pass.
unsafe fn record_texture_clear(d: &ash::Device, cmd: vk::CommandBuffer, texture: &SlotTexture) {
    let image = texture.0.image;
    let [reads, clear] = clear_scopes();
    // SAFETY: `cmd` is recording outside a render pass (caller). `UNDEFINED` as the old layout is
    // valid for an image in any layout.
    unsafe {
        image_barrier(
            d,
            cmd,
            image,
            (
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
            ),
            reads,
            clear,
        );
        clear_image(d, cmd, image);
    }
}

/// Makes the descriptor pool with [`PICTURE_DESCRIPTOR_SETS`] sets.
///
/// # Safety
/// `d` is valid and made `pipelines`.
pub(super) unsafe fn create_picture_pool(
    d: &ash::Device,
    pipelines: &Pipelines,
) -> Result<(vk::DescriptorPool, Vec<vk::DescriptorSet>), RenderError> {
    let sizes = pipelines.texture_pool_sizes(PICTURE_DESCRIPTOR_SETS);
    let info = vk::DescriptorPoolCreateInfo::default()
        .max_sets(PICTURE_DESCRIPTOR_SETS)
        .pool_sizes(&sizes);
    // SAFETY: valid device (caller).
    let pool = unsafe { d.create_descriptor_pool(&info, None) }.map_err(vk_err)?;
    let layouts = vec![pipelines.texture_set_layout(); PICTURE_DESCRIPTOR_SETS as usize];
    let alloc = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(pool)
        .set_layouts(&layouts);
    // SAFETY: the pool has room for exactly these sets.
    match unsafe { d.allocate_descriptor_sets(&alloc) } {
        Ok(sets) => Ok((pool, sets)),
        Err(e) => {
            // SAFETY: no set of the pool was handed out.
            unsafe { d.destroy_descriptor_pool(pool, None) };
            Err(vk_err(e))
        }
    }
}
