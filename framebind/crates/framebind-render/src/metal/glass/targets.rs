//! The target of one glass layer: the half-size texture its backdrops are drawn into and the smaller
//! levels its blur goes down to and back up from.

#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLCommandBuffer, MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};

use super::super::atlas::encode_clear;
use super::super::device::Device;
use super::super::{MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED, leak};
use crate::backend::RenderError;
use crate::geometry::Size;
use crate::glass::{MAX_BLUR_LEVELS, level_size};

type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// The pixel format of every level: the one whose rounding the reference models.
pub(super) const LEVEL_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm_sRGB;

/// A target's sides are multiples of this, in half-size pixels, so a surface that grows by a few
/// pixels a frame makes a new target rarely. It is a multiple of the deepest level's texel, so every
/// level is exactly half the one above it.
pub(crate) const TARGET_STEP_PX: u32 = 128;

/// A frame fills a target when the one it would make for itself is at least this share of it: one
/// over this number. A target no frame fills is let go, so a sheet's does not stay for a bar.
const FILLED_SHARE: u64 = 4;

/// The textures of one glass layer.
pub(crate) struct LayerTarget {
    size: Size,
    levels: [Texture; MAX_BLUR_LEVELS as usize],
    /// When a frame last filled it.
    filled: Instant,
}

/// The size of the target made for a layer that needs `need`.
fn stepped(need: Size) -> Size {
    Size {
        w: need.w.next_multiple_of(TARGET_STEP_PX),
        h: need.h.next_multiple_of(TARGET_STEP_PX),
    }
}

fn area(size: Size) -> u64 {
    u64::from(size.w) * u64::from(size.h)
}

/// A private texture of `size` that a pass draws into and the next one samples.
fn level_texture(device: &Device, size: Size) -> Result<Texture, RenderError> {
    // SAFETY: the descriptor is a plain value object; Metal reads the size when the texture is
    // made and checks it there.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            LEVEL_FORMAT,
            size.w as usize,
            size.h as usize,
            false,
        )
    };
    descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget);
    descriptor.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

impl LayerTarget {
    /// A target for a layer that needs `need` half-size pixels, no smaller on either axis than
    /// `replaced`, the one it takes the place of. A side of 0 or above `MAX_TEXTURE_SIDE_PX` is
    /// `Device(METAL_ALLOCATION_FAILED)` before Metal is asked.
    pub(crate) fn new(
        device: &Device,
        need: Size,
        replaced: Option<&LayerTarget>,
        now: Instant,
    ) -> Result<LayerTarget, RenderError> {
        let usable = |side: u32| (1..=MAX_TEXTURE_SIDE_PX).contains(&side);
        if !usable(need.w) || !usable(need.h) {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        let old = replaced.map_or(Size { w: 0, h: 0 }, LayerTarget::size);
        let fresh = stepped(need);
        let size = Size {
            w: fresh.w.max(old.w),
            h: fresh.h.max(old.h),
        };
        let level = |n: u8| level_texture(device, level_size(size, n));
        Ok(LayerTarget {
            size,
            levels: [level(0)?, level(1)?, level(2)?, level(3)?],
            filled: now,
        })
    }

    /// The size of level 0, in half-size pixels.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// The texture of `level`.
    pub(crate) fn level(&self, level: u8) -> &ProtocolObject<dyn MTLTexture> {
        &self.levels[usize::from(level)]
    }

    /// Whether a layer of `need` half-size pixels fits in it.
    pub(super) fn holds(&self, need: Size) -> bool {
        need.w <= self.size.w && need.h <= self.size.h
    }

    /// Notes that a frame at `now` used `need` of it: it stays when that is a fair share of it.
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if area(stepped(need)) * FILLED_SHARE >= area(self.size) {
            self.filled = now;
        }
    }

    /// When a frame last filled it.
    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }

    /// Encodes a pass on each level that sets every texel of it to zero.
    pub(super) fn encode_clear(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        self.levels
            .iter()
            .try_for_each(|level| encode_clear(command_buffer, level))
    }

    /// The texture of `level`, held, for a test that reads it back.
    #[cfg(test)]
    pub(crate) fn texture(&self, level: u8) -> Texture {
        self.levels[usize::from(level)].clone()
    }

    /// Keeps its textures alive for good: one more reference to each that is never released.
    pub(super) fn leak(&self) {
        for level in &self.levels {
            std::mem::forget(level.clone());
        }
        leak::note(self.levels.len());
    }

    /// Makes it `by` older.
    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        self.filled -= by;
    }
}
