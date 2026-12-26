//! The Vulkan calls behind [`PictureGpu`]: making a slot's texture, recording its copy and its
//! clear, the one-off clear of the purge and the drop, the fence wait and the descriptor pool.
//! They run only on a device.

use ash::vk;

use super::super::atlas_texture::{SampledImage, clear_image, image_barrier};
use super::super::device::Gpu;
use super::super::pipelines::Pipelines;
use super::super::purge::submit_and_wait;
use super::super::{Frame, WAIT_TIMEOUT_NS, vk_err};
use super::{PICTURE_DESCRIPTOR_SETS, PictureGpu};
use crate::backend::RenderError;

/// A slot's texture on the device: the image, its memory and its view.
pub(in crate::vulkan) struct SlotTexture(SampledImage);

/// The device and the frame the picture steps are carried out with.
pub(super) struct VulkanPictureOps<'a> {
    pub(super) gpu: &'a Gpu,
    pub(super) pipelines: &'a Pipelines,
    pub(super) frames: &'a [Frame],
    /// The command buffer being recorded: the frame's, or its glass pass's that goes before it, outside a
    /// render pass, while a frame applies its steps; frame 0's, idle, for a one-off clear.
    pub(super) cmd: vk::CommandBuffer,
    /// The frame's staging buffer; null outside a frame.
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
        // SAFETY: the device is valid for the backend's life.
        let image = unsafe { SampledImage::new(self.gpu, format, size) }.map_err(|e| match e {
            RenderError::Device(raw) => vk::Result::from_raw(raw),
            _ => vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        })?;
        // SAFETY: `set` is the pool's and free, so no pending command buffer binds it (caller);
        // the view was just made on this device.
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
            // 0 = tightly packed rows of `width` texels.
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
        // SAFETY: `cmd` records the frame outside its render pass and the staging buffer holds
        // the texels at `offset` (the caller's duty, `PictureSlots::apply`'s); the image was just
        // made, so `UNDEFINED` is its layout, and nothing read it before. The second barrier makes
        // the copy finish before any fragment shader of this or a later submission samples it.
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
        // SAFETY: `cmd` records outside a render pass (the caller's duty).
        unsafe { record_texture_clear(&self.gpu.device, self.cmd, texture) };
    }

    unsafe fn clear_now(
        &mut self,
        textures: &mut dyn Iterator<Item = &SlotTexture>,
    ) -> Result<(), vk::Result> {
        let d = &self.gpu.device;
        // SAFETY: the device is idle (the caller's duty), so `cmd`, frame 0's, is not pending, and
        // its pool was made with `RESET_COMMAND_BUFFER` (`init`); the wait at the end makes the
        // clears finish before the textures are destroyed.
        unsafe {
            submit_and_wait(self.gpu, self.cmd, |cmd| {
                for texture in textures {
                    record_texture_clear(d, cmd, texture);
                }
            })
        }
    }

    unsafe fn destroy(&mut self, mut texture: SlotTexture) {
        // SAFETY: no submission uses the texture (the caller's duty).
        unsafe { texture.0.destroy(&self.gpu.device) };
    }

    fn wait_frame(&mut self, frame: usize) -> Result<(), vk::Result> {
        let fence = self.frames[frame].in_flight;
        // SAFETY: the fence belongs to this device and is not destroyed while waited on.
        unsafe {
            self.gpu
                .device
                .wait_for_fences(&[fence], true, WAIT_TIMEOUT_NS)
        }
    }
}

/// What the clear of a released texture waits for, and the clear: the stages and the accesses of its
/// barrier. The first scope is the fragment shader stage of every earlier command, an earlier frame still
/// in flight included: there the texture is sampled, on the screen and under glass. It has no access, as a
/// read leaves nothing to make visible.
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

/// Records a clear of `texture` to zero, which waits for every sampling of it ([`clear_scopes`]);
/// `UNDEFINED` lets the driver drop the contents the clear
/// replaces. The texture is left in `TRANSFER_DST_OPTIMAL`, to be destroyed.
///
/// # Safety
/// `cmd` is recording outside a render pass.
unsafe fn record_texture_clear(d: &ash::Device, cmd: vk::CommandBuffer, texture: &SlotTexture) {
    let image = texture.0.image;
    let [reads, clear] = clear_scopes();
    // SAFETY: `cmd` records outside a render pass (caller); `UNDEFINED` as the old layout is valid
    // whatever layout the image is in.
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

/// Makes the picture pool and its [`PICTURE_DESCRIPTOR_SETS`] sets of the glyph atlases' layout,
/// once, at the backend's start. On an error the pool, when made, is destroyed.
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
    // SAFETY: valid device and create info (caller).
    let pool = unsafe { d.create_descriptor_pool(&info, None) }.map_err(vk_err)?;
    let layouts = vec![pipelines.texture_set_layout(); PICTURE_DESCRIPTOR_SETS as usize];
    let alloc = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(pool)
        .set_layouts(&layouts);
    // SAFETY: the pool holds room for exactly these sets of that layout (made above).
    match unsafe { d.allocate_descriptor_sets(&alloc) } {
        Ok(sets) => Ok((pool, sets)),
        Err(e) => {
            // SAFETY: no set of the pool was handed out or used.
            unsafe { d.destroy_descriptor_pool(pool, None) };
            Err(vk_err(e))
        }
    }
}
