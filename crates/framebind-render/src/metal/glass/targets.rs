//! The textures of the glass pass.
//!
//! A layer's target holds its shrunk backdrops at half size, a chain of smaller mip levels for the
//! blur and, where a surface reads it, a second half-size texture for rung 1 (`glass/levels.rs`).
//! The composite reads the whole chain, so its sampler can mix two rungs in one read. The page is
//! the texture a surface's backdrop is drawn on before it is shrunk, one for all layers.
//!
//! The backdrop's draws blend in linear light, so they write the page through an sRGB view. The
//! shrink, the blurs and the composite work on the encoded bytes and use the textures without a
//! transfer curve.

#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSRange;
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureType,
    MTLTextureUsage,
};

use super::super::device::Device;
use super::super::{MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED};
use crate::backend::RenderError;
use crate::draw_plan::glass::{grown, holds, is_filled, is_usable};
use crate::geometry::Size;
use crate::glass::{DEEPEST_LEVEL, level_size, rung_level};

pub(super) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// The bytes are sRGB-encoded colour, read and written as they are.
pub(super) const LEVEL_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm;

/// The same bytes, decoded when read and encoded when written. A view may differ from its texture
/// in the transfer curve without a usage flag.
pub(super) const DRAWN_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm_sRGB;

/// Level 0 among them.
const LEVELS: usize = DEEPEST_LEVEL as usize + 1;

pub(crate) struct LayerTarget {
    size: Size,
    /// Level 0, then a view of each mip level of `wide_blurs`.
    levels: [Texture; LEVELS],
    /// Mip level `n` is level `n + 1`.
    wide_blurs: Texture,
    /// Rung 1, the size of level 0, and when a frame last needed it.
    light_blur: Option<(Texture, Instant)>,
    /// When a frame last filled it.
    filled: Instant,
}

/// A private texture with `mips` mip levels that passes draw into and others sample.
fn level_texture(device: &Device, size: Size, mips: usize) -> Result<Texture, RenderError> {
    // SAFETY: the descriptor holds the size as a value, and Metal checks it when the texture is
    // made.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            LEVEL_FORMAT,
            size.w as usize,
            size.h as usize,
            mips > 1,
        )
    };
    // SAFETY: the count is 1 or that of a level's halvings, each of which leaves both sides whole
    // (`TARGET_STEP_PX`), so the size allows it. Metal checks it when the texture is made.
    unsafe { descriptor.setMipmapLevelCount(mips) };
    descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget);
    descriptor.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

/// A pass can write one mip level while it samples another only through separate views.
fn mip_view(texture: &Texture, mip: usize) -> Result<Texture, RenderError> {
    // SAFETY: `mip` is below the level count the texture was made with, and the texture has one
    // slice.
    let view = unsafe {
        texture.newTextureViewWithPixelFormat_textureType_levels_slices(
            LEVEL_FORMAT,
            MTLTextureType::Type2D,
            NSRange::new(mip, 1),
            NSRange::new(0, 1),
        )
    };
    view.ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

fn drawn_view(texture: &Texture) -> Result<Texture, RenderError> {
    texture
        .newTextureViewWithPixelFormat(DRAWN_FORMAT)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

impl LayerTarget {
    /// A target of at least `need` half-size texels, and no smaller on either axis than `replaced`.
    pub(crate) fn new(
        device: &Device,
        need: Size,
        replaced: Option<&LayerTarget>,
        now: Instant,
    ) -> Result<LayerTarget, RenderError> {
        if !is_usable(need, MAX_TEXTURE_SIDE_PX) {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        let size = grown(need, replaced.map(LayerTarget::size));
        let wide_blurs = level_texture(device, level_size(size, 1), LEVELS - 1)?;
        let mip = |n: usize| mip_view(&wide_blurs, n);
        let half = level_texture(device, size, 1)?;
        let levels = [half, mip(0)?, mip(1)?, mip(2)?, mip(3)?, mip(4)?, mip(5)?];
        Ok(LayerTarget {
            size,
            levels,
            wide_blurs,
            light_blur: None,
            filled: now,
        })
    }

    /// Notes that a frame at `now` reads rung 1, and makes its texture if there is none.
    pub(crate) fn need_light_blur(
        &mut self,
        device: &Device,
        now: Instant,
    ) -> Result<(), RenderError> {
        if let Some((_, needed)) = &mut self.light_blur {
            *needed = now;
        } else {
            self.light_blur = Some((level_texture(device, self.size, 1)?, now));
        }
        Ok(())
    }

    /// Takes rung 1's texture out when `idle` says so of the time a frame last needed it.
    pub(super) fn take_light_blur(&mut self, idle: impl Fn(Instant) -> bool) -> Option<Texture> {
        let unused = self.light_blur.take_if(|(_, needed)| idle(*needed));
        unused.map(|(texture, _)| texture)
    }

    /// The size of level 0.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    pub(crate) fn level(&self, level: u8) -> &ProtocolObject<dyn MTLTexture> {
        &self.levels[usize::from(level)]
    }

    /// The texture that holds rung `rung`. `None` for rung 1 while it has no texture.
    pub(crate) fn rung(&self, rung: u8) -> Option<&ProtocolObject<dyn MTLTexture>> {
        match rung {
            1 => self.light_blur.as_ref().map(|(texture, _)| &**texture),
            _ => Some(self.level(rung_level(rung))),
        }
    }

    /// Level 0 stands in while there is no light blur, and no surface of the layer reads it then.
    pub(super) fn light_blur(&self) -> &ProtocolObject<dyn MTLTexture> {
        self.rung(1).unwrap_or(self.level(0))
    }

    /// Rung 2 and up as mip levels.
    pub(super) fn wide_blurs(&self) -> &ProtocolObject<dyn MTLTexture> {
        &self.wide_blurs
    }

    pub(super) fn holds(&self, need: Size) -> bool {
        holds(self.size, need)
    }

    /// Notes that a frame at `now` used `need` of it, which keeps it when that is a fair share.
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if is_filled(need, self.size) {
            self.filled = now;
        }
    }

    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }

    /// The levels are views, which hold `wide_blurs`.
    pub(super) fn textures(&self) -> impl Iterator<Item = &Texture> {
        let light_blur = self.light_blur.iter().map(|(texture, _)| texture);
        self.levels.iter().chain(light_blur)
    }

    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        self.filled -= by;
        if let Some((_, needed)) = &mut self.light_blur {
            *needed -= by;
        }
    }
}

/// The texture a surface's backdrop is drawn on, a row of its strips at a time. A pass clears only
/// the pixels its row takes, so the rest holds earlier backdrops until the whole texture is zeroed.
pub(crate) struct PageTarget {
    size: Size,
    texture: Texture,
    /// The texture as its draws write it ([`DRAWN_FORMAT`]).
    drawn: Texture,
    /// When a frame last filled it.
    filled: Instant,
}

impl PageTarget {
    /// A page of at least `need`, and no smaller on either axis than `replaced`.
    pub(super) fn new(
        device: &Device,
        need: Size,
        replaced: Option<&PageTarget>,
        now: Instant,
    ) -> Result<PageTarget, RenderError> {
        if !is_usable(need, MAX_TEXTURE_SIDE_PX) {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        let size = grown(need, replaced.map(PageTarget::size));
        let texture = level_texture(device, size, 1)?;
        Ok(PageTarget {
            size,
            drawn: drawn_view(&texture)?,
            texture,
            filled: now,
        })
    }

    pub(super) fn size(&self) -> Size {
        self.size
    }

    pub(super) fn texture(&self) -> &Texture {
        &self.texture
    }

    pub(super) fn drawn(&self) -> &ProtocolObject<dyn MTLTexture> {
        &self.drawn
    }

    pub(super) fn holds(&self, need: Size) -> bool {
        holds(self.size, need)
    }

    /// As [`LayerTarget::note_use`].
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if is_filled(need, self.size) {
            self.filled = now;
        }
    }

    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }

    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        self.filled -= by;
    }
}
