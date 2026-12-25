//! The textures of the glass pass. A layer's target: the half-size texture that holds its shrunk
//! backdrops, one with a mip level for each smaller level its blur goes down to, which then holds the
//! rung written up from the level below, and, for a layer whose surfaces read rung 1, a second
//! half-size texture for it (`glass/levels.rs`). A blur pass reads one mip level and writes another
//! through a view of each; the composite reads the whole chain, so its sampler mixes two rungs in one
//! read. And the page, on which every surface's backdrop is drawn before it is shrunk, whole or in strips:
//! one for all layers, as large as the glass plan says (`draw_plan/glass/page.rs`).
//!
//! **Two formats over one memory.** The backdrop's draws blend in linear light, as the main pass
//! does, so they write the page through an sRGB view. The shrink, the blurs and the composite work
//! on the encoded values the textures hold, as the model was fitted, so every other pass reads and
//! writes a texture itself, whose format has no transfer curve.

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
use crate::draw_plan::glass::TARGET_STEP_PX;
use crate::geometry::Size;
use crate::glass::{DEEPEST_LEVEL, level_size, rung_level};

pub(super) type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// The pixel format of every level: its bytes are sRGB-encoded colour, read and written as they are.
pub(super) const LEVEL_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm;

/// The format of the views the backdrop's draws blend through: the same bytes, decoded to linear
/// light when read and encoded when written. The two formats differ in the transfer curve only, which
/// a view may change with no usage flag.
pub(super) const DRAWN_FORMAT: MTLPixelFormat = MTLPixelFormat::RGBA8Unorm_sRGB;

/// A frame fills a target when the one it would make for itself is at least this share of it: one
/// over this number. A target no frame fills is let go, so a sheet's does not stay for a bar.
const FILLED_SHARE: u64 = 4;

/// How many levels a layer's target has, level 0 among them.
const LEVELS: usize = DEEPEST_LEVEL as usize + 1;

/// The textures of one glass layer.
pub(crate) struct LayerTarget {
    size: Size,
    /// Level 0, then a view of each mip level of `wide_blurs`.
    levels: [Texture; LEVELS],
    /// The smaller levels as one texture: mip level `n` is level `n + 1`.
    wide_blurs: Texture,
    /// Rung 1, the size of level 0, and when a frame last needed it: made for the first surface that
    /// reads it, and let go on its own when none does.
    light_blur: Option<(Texture, Instant)>,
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

/// A private texture of `size` with `mips` mip levels that passes draw into and others sample.
fn level_texture(device: &Device, size: Size, mips: usize) -> Result<Texture, RenderError> {
    // SAFETY: the descriptor is a plain value object; Metal reads the size when the texture is
    // made and checks it there.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            LEVEL_FORMAT,
            size.w as usize,
            size.h as usize,
            mips > 1,
        )
    };
    // SAFETY: the count is 1, or that of a level's halvings, each of which leaves both sides whole
    // (`TARGET_STEP_PX`): fewer than the size allows. Metal checks it when the texture is made.
    unsafe { descriptor.setMipmapLevelCount(mips) };
    descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget);
    descriptor.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

/// A view of mip level `mip` of `texture`, a texture of its own to a pass. It holds the texture.
fn mip_view(texture: &Texture, mip: usize) -> Result<Texture, RenderError> {
    // SAFETY: `mip` is below the level count the texture was made with ([`LayerTarget::new`]), and it has
    // one slice.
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

/// The size of a texture made for `need` in the place of one of `old`: stepped, and no smaller than that
/// one on either axis.
fn grown(need: Size, old: Size) -> Size {
    Size {
        w: stepped(need).w.max(old.w),
        h: stepped(need).h.max(old.h),
    }
}

/// Whether Metal makes a texture of `need`: neither side 0 or above `MAX_TEXTURE_SIDE_PX`.
fn is_usable(need: Size) -> bool {
    [need.w, need.h]
        .iter()
        .all(|side| (1..=MAX_TEXTURE_SIDE_PX).contains(side))
}

/// Whether a frame that used `need` of a texture of `size` keeps it.
fn is_filled(need: Size, size: Size) -> bool {
    area(stepped(need)) * FILLED_SHARE >= area(size)
}

const NO_SIZE: Size = Size { w: 0, h: 0 };

/// `texture` seen in [`DRAWN_FORMAT`]. It holds the texture.
fn drawn_view(texture: &Texture) -> Result<Texture, RenderError> {
    texture
        .newTextureViewWithPixelFormat(DRAWN_FORMAT)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

impl LayerTarget {
    /// A target for a layer that needs `need` half-size texels, no smaller on either axis than
    /// `replaced`, the one it takes the place of. It has no texture for rung 1 yet. A side of 0 or above
    /// `MAX_TEXTURE_SIDE_PX` is `Device(METAL_ALLOCATION_FAILED)` before Metal is asked.
    pub(crate) fn new(
        device: &Device,
        need: Size,
        replaced: Option<&LayerTarget>,
        now: Instant,
    ) -> Result<LayerTarget, RenderError> {
        if !is_usable(need) {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        let size = grown(need, replaced.map_or(NO_SIZE, LayerTarget::size));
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

    /// Notes that a frame at `now` reads rung 1 from it, and makes the texture it lacks.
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

    /// Rung 1's texture, taken out, when `idle` says so of the time a frame last needed it.
    pub(super) fn take_light_blur(&mut self, idle: impl Fn(Instant) -> bool) -> Option<Texture> {
        let unused = self.light_blur.take_if(|(_, needed)| idle(*needed));
        unused.map(|(texture, _)| texture)
    }

    /// The size of level 0, in half-size pixels.
    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// The texture of `level`.
    pub(crate) fn level(&self, level: u8) -> &ProtocolObject<dyn MTLTexture> {
        &self.levels[usize::from(level)]
    }

    /// The texture that holds rung `rung`: level 0 as it is drawn for rung 0, rung 1's own, or the level
    /// under it for a rung written up into that. `None` for rung 1 where it has none.
    pub(crate) fn rung(&self, rung: u8) -> Option<&ProtocolObject<dyn MTLTexture>> {
        match rung {
            1 => self.light_blur.as_ref().map(|(texture, _)| &**texture),
            _ => Some(self.level(rung_level(rung))),
        }
    }

    /// The light blur as the composite binds it: level 0 stands in where it has none, which no surface of
    /// its layer reads then.
    pub(super) fn light_blur(&self) -> &ProtocolObject<dyn MTLTexture> {
        self.rung(1).unwrap_or(self.level(0))
    }

    /// The wide blurs, rung 2 and up as mip levels.
    pub(super) fn wide_blurs(&self) -> &ProtocolObject<dyn MTLTexture> {
        &self.wide_blurs
    }

    /// Whether a layer of `need` half-size texels fits in it.
    pub(super) fn holds(&self, need: Size) -> bool {
        need.w <= self.size.w && need.h <= self.size.h
    }

    /// Notes that a frame at `now` used `need` of it: it stays when that is a fair share of its
    /// half-size target.
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if is_filled(need, self.size) {
            self.filled = now;
        }
    }

    /// When a frame last filled it.
    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }

    /// Every texture it holds, the wide blurs by level: together the views are its memory, and each holds
    /// it.
    pub(super) fn textures(&self) -> impl Iterator<Item = &Texture> {
        let light_blur = self.light_blur.iter().map(|(texture, _)| texture);
        self.levels.iter().chain(light_blur)
    }

    /// Makes it `by` older.
    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        self.filled -= by;
        if let Some((_, needed)) = &mut self.light_blur {
            *needed -= by;
        }
    }
}

/// The page: the texture a surface's backdrop is drawn on at the surface's own size, a row of its strips
/// at a time. Nothing reads a row after its shrink. A pass clears and writes only the pixels its row takes,
/// so the rest of the texture holds what earlier passes drew until it is zeroed whole, when it goes.
pub(crate) struct PageTarget {
    size: Size,
    texture: Texture,
    /// The texture as its draws write it ([`DRAWN_FORMAT`]).
    drawn: Texture,
    /// When a frame last filled it.
    filled: Instant,
}

impl PageTarget {
    /// A page of at least `need`, no smaller on either axis than `replaced`, the one it takes the place
    /// of. A side of 0 or above `MAX_TEXTURE_SIDE_PX` is `Device(METAL_ALLOCATION_FAILED)` before Metal
    /// is asked.
    pub(super) fn new(
        device: &Device,
        need: Size,
        replaced: Option<&PageTarget>,
        now: Instant,
    ) -> Result<PageTarget, RenderError> {
        if !is_usable(need) {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        let size = grown(need, replaced.map_or(NO_SIZE, |page| page.size));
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

    /// The page as the shrink reads it.
    pub(super) fn texture(&self) -> &Texture {
        &self.texture
    }

    /// The page as the backdrop's draws write it: a view, the memory of the texture.
    pub(super) fn drawn(&self) -> &ProtocolObject<dyn MTLTexture> {
        &self.drawn
    }

    /// Whether `need` pixels fit on it.
    pub(super) fn holds(&self, need: Size) -> bool {
        need.w <= self.size.w && need.h <= self.size.h
    }

    /// Notes that a frame at `now` drew on `need` of it: it stays when that is a fair share of it.
    pub(super) fn note_use(&mut self, need: Size, now: Instant) {
        if is_filled(need, self.size) {
            self.filled = now;
        }
    }

    /// When a frame last filled it.
    pub(super) fn last_filled(&self) -> Instant {
        self.filled
    }

    /// Makes it `by` older.
    #[cfg(test)]
    pub(super) fn age(&mut self, by: Duration) {
        self.filled -= by;
    }
}
