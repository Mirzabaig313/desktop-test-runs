//! The off-screen output: a private texture, and a shared buffer its pixels are copied to.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLCommandBuffer, MTLCommandEncoder, MTLDevice, MTLOrigin,
    MTLPixelFormat, MTLSize, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};

use super::METAL_ALLOCATION_FAILED;
use super::device::{Device, Gpu, SharedBuffer};
use super::output::{Acquired, Output};
use super::owed::Texture;
use crate::backend::RenderError;
use crate::geometry::Size;
use crate::testing::reference::Image;

const BYTES_PER_PIXEL: u64 = 4;

/// The readback buffer holds the last frame, top row first, with no padding.
pub(crate) struct Offscreen {
    texture: Retained<ProtocolObject<dyn MTLTexture>>,
    readback: SharedBuffer,
    size: Size,
    /// The committed count at the last `Renderer::read_image`. There is an unread frame only while
    /// it is lower than the renderer's count.
    pub(super) frames_read: u64,
}

impl Offscreen {
    pub(crate) fn new(device: &Device, size: Size) -> Result<Offscreen, RenderError> {
        Offscreen::with_format(device, size, MTLPixelFormat::RGBA8Unorm_sRGB)
    }

    /// `format` has 4 bytes a pixel.
    pub(crate) fn with_format(
        device: &Device,
        size: Size,
        format: MTLPixelFormat,
    ) -> Result<Offscreen, RenderError> {
        // First, since it refuses a side of 0, which Metal must not be asked for.
        let bytes = BYTES_PER_PIXEL * u64::from(size.w) * u64::from(size.h);
        let readback = SharedBuffer::new(device, bytes)?;
        // SAFETY: the descriptor holds the size as a value, and Metal checks it when the texture is
        // made.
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

    #[cfg(test)]
    pub(crate) fn texture_handle(&self) -> Retained<ProtocolObject<dyn MTLTexture>> {
        self.texture.clone()
    }

    /// The last frame's pixels. Zeroes the readback buffer.
    ///
    /// # Safety
    /// The command buffer of the last [`Output::finish`] has completed, and no later one is
    /// committed.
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

    fn finish(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        let blit = command_buffer
            .blitCommandEncoder()
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        let (width, height) = (self.size.w as usize, self.size.h as usize);
        let row_bytes = BYTES_PER_PIXEL as usize * width;
        // SAFETY: the region is the whole texture, and the buffer holds `4 * width * height` bytes
        // with these strides. The command buffer retains both.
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

    fn add_textures(&self, into: &mut Vec<Texture>) {
        into.push(self.texture.clone());
    }
}
