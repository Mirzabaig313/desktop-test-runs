//! The off-screen output: the target a frame is drawn into, and the shared buffer its pixels are
//! copied to.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandEncoder, MTLDevice, MTLOrigin,
    MTLPixelFormat, MTLSize, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};

use super::METAL_ALLOCATION_FAILED;
use super::atlas::encode_clear;
use super::device::{Device, Gpu, SharedBuffer};
use super::leak;
use super::output::{Acquired, Output};
use crate::backend::RenderError;
use crate::geometry::Size;
use crate::testing::reference::Image;

/// The bytes of one pixel: 8 bits each of four channels.
const BYTES_PER_PIXEL: u64 = 4;

/// A private four-channel sRGB texture (`RGBA8Unorm_sRGB`, from `Offscreen::new`) frames are drawn
/// into, and the shared buffer holding the last frame's rows of `4 * width` bytes, top row first.
pub(crate) struct Offscreen {
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
    readback: SharedBuffer,
    size: Size,
    /// How many committed frames `Renderer::read_image` has returned the last of: a read finds a
    /// frame only while this is below the committed count.
    pub(super) frames_read: u64,
}

impl Offscreen {
    /// An off-screen output of `size`. `Renderer::new` refuses an unusable surface first. Here,
    /// a texture Metal does not make is `Device(METAL_ALLOCATION_FAILED)`, and so is a readback
    /// buffer of 0 bytes, which `SharedBuffer::new` refuses: that is what refuses a side of 0.
    pub(crate) fn new(device: &Device, size: Size) -> Result<Offscreen, RenderError> {
        Offscreen::with_format(device, size, MTLPixelFormat::RGBA8Unorm_sRGB)
    }

    /// An off-screen output of `size` with a target of pixel format `format`: a 4-byte one (the
    /// readback copies 4 bytes a pixel). `new` is this with `RGBA8Unorm_sRGB`; the tests of the
    /// layer's `BGRA8Unorm_sRGB` draw into the other order.
    pub(crate) fn with_format(
        device: &Device,
        size: Size,
        format: MTLPixelFormat,
    ) -> Result<Offscreen, RenderError> {
        // First, so a side of 0 is refused before Metal is asked for a texture.
        let bytes = BYTES_PER_PIXEL * u64::from(size.w) * u64::from(size.h);
        let readback = SharedBuffer::new(device, bytes)?;
        // SAFETY: the descriptor is a plain value object; Metal reads the size when the texture
        // is made and checks it there.
        let descriptor = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                format,
                size.w as usize,
                size.h as usize,
                false,
            )
        };
        descriptor.setUsage(MTLTextureUsage::RenderTarget);
        descriptor.setStorageMode(MTLStorageMode::Private);
        let texture = device
            .newTextureWithDescriptor(&descriptor)
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        Ok(Offscreen {
            texture,
            readback,
            size,
            frames_read: 0,
        })
    }

    /// The texture, for tests that read it back.
    #[cfg(test)]
    pub(crate) fn texture_handle(&self) -> Retained<ProtocolObject<dyn MTLTexture>> {
        self.texture.clone()
    }

    /// The last frame's pixels as an image, then zeroes the readback buffer.
    ///
    /// # Safety
    /// The command buffer that carried the last [`Output::finish`] has completed, and
    /// no later frame's copy is committed: the caller waited on that frame's event.
    pub(crate) unsafe fn read(&mut self) -> Image {
        // SAFETY: no command buffer writes the readback buffer (this function's contract).
        let pixels = unsafe { self.readback.bytes() }.to_vec();
        // SAFETY: as above, no command buffer touches the buffer.
        unsafe { self.readback.wipe_front(self.readback.size()) };
        Image {
            width: self.size.w,
            height: self.size.h,
            pixels,
        }
    }
}

impl Output for Offscreen {
    fn begin(&mut self, _gpu: &Gpu) -> Result<Option<Acquired>, RenderError> {
        Ok(Some(Acquired {
            texture: self.texture.clone(),
            size_differs: false,
        }))
    }

    /// Encodes the copy of the texture to the readback buffer into `command_buffer`, after the
    /// render pass. An encoder Metal does not make is `Device(METAL_ALLOCATION_FAILED)`.
    fn finish(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        let blit = command_buffer
            .blitCommandEncoder()
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        let (width, height) = (self.size.w as usize, self.size.h as usize);
        let row_bytes = BYTES_PER_PIXEL as usize * width;
        // SAFETY: the source is this target's texture and the region is the whole of it (level 0,
        // slice 0); the buffer holds `4 * width * height` bytes (made in `new`), the offset is 0
        // and the row and image strides are exactly the texture's, so no byte past the buffer is
        // written. Both objects outlive the command buffer: the renderer keeps them until the
        // last frame's wait.
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toBuffer_destinationOffset_destinationBytesPerRow_destinationBytesPerImage(
                &self.texture,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
                MTLSize {
                    width,
                    height,
                    depth: 1,
                },
                self.readback.buffer(),
                0,
                row_bytes,
                row_bytes * height,
            );
        }
        blit.endEncoding();
        Ok(())
    }

    fn size(&self) -> Size {
        self.size
    }

    /// The texture holds the last frame, which can show what was drawn, so the renderer's drop
    /// clears it.
    fn encode_release(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        encode_clear(command_buffer, &self.texture)
    }

    /// One more reference that is never released, so dropping the target leaves the texture.
    fn leak_textures(&self) {
        std::mem::forget(self.texture.clone());
        leak::note(1);
    }
}
