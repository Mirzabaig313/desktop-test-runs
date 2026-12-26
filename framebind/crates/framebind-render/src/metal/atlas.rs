//! The two glyph atlas textures (grey `R8Unorm`, colour `RGBA8Unorm_sRGB`, private storage),
//! the steps that change them (a new texture, a clear, copies from staging) and the clear that
//! runs before a texture goes.
//!
//! Glyph pixels in an atlas can show what text was drawn, so a texture is zeroed by a render
//! pass before its last reference goes: a replaced one in its frame, then kept until that frame is seen
//! done (`released.rs`), a current one when the renderer is dropped. Metal does not promise a new private texture's contents, so a
//! new texture is zeroed too: the plan's model is a texture of zeros.

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandEncoder,
    MTLDevice, MTLLoadAction, MTLOrigin, MTLPixelFormat, MTLRenderPassDescriptor, MTLSize,
    MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};

use super::device::Device;
use super::encode::AtlasView;
use super::owed::Texture;
use super::released::Released;
use super::{MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED};
use crate::backend::{Atlas, RenderError, TextureUpload};
use crate::upload_plan::{CopyRegion, UploadPlan, plan_uploads};

/// An atlas texture and its side in texels.
struct AtlasTexture {
    texture: Texture,
    side: u32,
}

/// The grey and the colour atlas, each with no texture until its first valid resize (index 0
/// grey, 1 colour).
///
/// A resize makes its new texture in `staged`, where this frame's passes use it, and
/// [`Atlases::commit_staged`] makes it current only once the command buffer is committed: a frame
/// that fails to encode leaves the old textures current, so the drop still clears them, and drops
/// the staged ones, which no GPU work touched.
#[derive(Default)]
pub(crate) struct Atlases {
    current: [Option<AtlasTexture>; 2],
    staged: [Option<AtlasTexture>; 2],
}

/// The position of `atlas` in a pair ordered grey, then colour: [`Atlases`]' arrays and the
/// frame's atlas views.
pub(super) fn index(atlas: Atlas) -> usize {
    match atlas {
        Atlas::Grey => 0,
        Atlas::Color => 1,
    }
}

fn pixel_format(atlas: Atlas) -> MTLPixelFormat {
    match atlas {
        Atlas::Grey => MTLPixelFormat::R8Unorm,
        Atlas::Color => MTLPixelFormat::RGBA8Unorm_sRGB,
    }
}

/// A private texture of `width` by `height` texels of `format`, which a shader samples and a render
/// pass clears.
pub(super) fn sampled_texture(
    device: &Device,
    format: MTLPixelFormat,
    [width, height]: [u32; 2],
) -> Result<Texture, RenderError> {
    // SAFETY: the descriptor is a plain value object; Metal reads the size when the texture is
    // made and checks it there.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            format,
            width as usize,
            height as usize,
            false,
        )
    };
    descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::RenderTarget);
    descriptor.setStorageMode(MTLStorageMode::Private);
    device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

/// A texture of `side` by `side` texels for `atlas`.
fn new_texture(device: &Device, atlas: Atlas, side: u32) -> Result<AtlasTexture, RenderError> {
    let texture = sampled_texture(device, pixel_format(atlas), [side, side])?;
    Ok(AtlasTexture { texture, side })
}

/// Encodes a render pass that sets every texel of `texture` to zero.
pub(super) fn encode_clear(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
) -> Result<(), RenderError> {
    encode_fill(command_buffer, texture, 0.0)
}

/// Encodes a render pass that sets every channel of every texel of `texture` to `value`.
fn encode_fill(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
    value: f64,
) -> Result<(), RenderError> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: attachment 0 is below Metal's 8 colour attachments, and the array belongs to the
    // descriptor just made.
    let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setTexture(Some(texture));
    attachment.setLoadAction(MTLLoadAction::Clear);
    attachment.setStoreAction(MTLStoreAction::Store);
    attachment.setClearColor(MTLClearColor {
        red: value,
        green: value,
        blue: value,
        alpha: value,
    });
    let encoder = command_buffer
        .renderCommandEncoderWithDescriptor(&pass)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
    encoder.endEncoding();
    Ok(())
}

impl Atlases {
    /// Both atlases with no texture.
    pub(crate) fn new() -> Atlases {
        Atlases::default()
    }

    /// The texture a frame in encoding uses for `atlas`: the staged one, else the current one.
    fn in_frame(&self, atlas: Atlas) -> Option<&AtlasTexture> {
        let i = index(atlas);
        self.staged[i].as_ref().or(self.current[i].as_ref())
    }

    /// The plans of both atlases for one frame's `uploads`: the grey bytes start at offset 0 of
    /// staging and the colour bytes follow them, as the Vulkan frame places them.
    pub(crate) fn plans<'a>(&self, uploads: &'a [TextureUpload]) -> [UploadPlan<'a>; 2] {
        let side = |atlas: Atlas| self.current[index(atlas)].as_ref().map(|t| t.side);
        let grey = plan_uploads(
            uploads,
            Atlas::Grey,
            side(Atlas::Grey),
            MAX_TEXTURE_SIDE_PX,
            0,
        );
        let color = plan_uploads(
            uploads,
            Atlas::Color,
            side(Atlas::Color),
            MAX_TEXTURE_SIDE_PX,
            grey.staging_bytes,
        );
        [grey, color]
    }

    /// Encodes the plans' steps into `command_buffer`, before any pass that samples the atlases:
    /// for an atlas with a resize, a zeroing pass on the old texture (before its last reference
    /// goes) and a new texture, zeroed, kept staged; for a clear, a zeroing pass; then the copies
    /// of the regions from `staging`, in one blit encoder unless regions overlap: each further copy
    /// of a plan has an encoder of its own, whose writes Metal puts after those of the one before
    /// (a tracked texture). A texture Metal does not make is
    /// `Device(METAL_ALLOCATION_FAILED)`. Either way the caller ends the frame with
    /// [`Atlases::commit_staged`] (the command buffer was committed) or
    /// [`Atlases::discard_staged`] (it was not).
    ///
    /// `staging` holds the plans' regions at their offsets (`None` only when there are none).
    pub(crate) fn encode_uploads(
        &mut self,
        device: &Device,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        plans: &[UploadPlan<'_>; 2],
        staging: Option<&ProtocolObject<dyn MTLBuffer>>,
    ) -> Result<(), RenderError> {
        for (atlas, plan) in [Atlas::Grey, Atlas::Color].into_iter().zip(plans) {
            self.encode_texture_steps(device, command_buffer, atlas, plan)?;
        }
        let Some(staging) = staging else {
            return Ok(());
        };
        if plans.iter().all(|plan| plan.regions.is_empty()) {
            return Ok(());
        }
        let next_blit = || {
            command_buffer
                .blitCommandEncoder()
                .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
        };
        let mut blit = next_blit()?;
        for (atlas, plan) in [Atlas::Grey, Atlas::Color].into_iter().zip(plans) {
            let Some(target) = self.in_frame(atlas) else {
                continue;
            };
            for (i, regions) in plan.copies().enumerate() {
                if i > 0 {
                    blit.endEncoding();
                    blit = next_blit()?;
                }
                for region in regions {
                    let texel = atlas.bytes_per_texel();
                    copy_region(&blit, staging, texel, region, &target.texture);
                }
            }
        }
        blit.endEncoding();
        Ok(())
    }

    /// The resize and clear of one atlas's plan.
    fn encode_texture_steps(
        &mut self,
        device: &Device,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
        atlas: Atlas,
        plan: &UploadPlan<'_>,
    ) -> Result<(), RenderError> {
        let i = index(atlas);
        if let Some(side) = plan.resize {
            let fresh = new_texture(device, atlas, side)?;
            if let Some(old) = &self.current[i] {
                encode_clear(command_buffer, &old.texture)?;
            }
            // Metal mostly hands out zeroed memory, which would hide a clear that is missing.
            #[cfg(test)]
            encode_fill(command_buffer, &fresh.texture, 1.0)?;
            encode_clear(command_buffer, &fresh.texture)?;
            self.staged[i] = Some(fresh);
        } else if plan.clear
            && let Some(texture) = &self.current[i]
        {
            encode_clear(command_buffer, &texture.texture)?;
        }
        Ok(())
    }

    /// Makes the staged textures current, after the command buffer that clears the old ones and
    /// uses the new ones was committed as frame slot `slot`'s. The old textures go to `released`,
    /// which keeps them until that command buffer is seen done.
    pub(super) fn commit_staged(&mut self, slot: usize, released: &mut Released) {
        for (current, staged) in self.current.iter_mut().zip(&mut self.staged) {
            if let Some(fresh) = staged.take()
                && let Some(old) = current.replace(fresh)
            {
                released.push_cleared(slot, old.texture);
            }
        }
    }

    /// Drops the staged textures of a frame that was not committed: no GPU work touched them, and
    /// the current textures, whose clear never ran, stay current.
    pub(crate) fn discard_staged(&mut self) {
        self.staged = [None, None];
    }

    /// The current textures. A staged one holds nothing: its frame was not committed.
    pub(super) fn textures(&self) -> impl Iterator<Item = &Texture> {
        self.current.iter().flatten().map(|atlas| &atlas.texture)
    }

    /// The atlases the frame in encoding samples, grey first.
    pub(crate) fn views(&self) -> [Option<AtlasView<'_>>; 2] {
        [Atlas::Grey, Atlas::Color].map(|atlas| {
            self.in_frame(atlas).map(|texture| AtlasView {
                texture: &texture.texture,
                side: texture.side,
            })
        })
    }

    /// The current texture of `atlas`, for tests that read it back.
    #[cfg(test)]
    pub(crate) fn texture(&self, atlas: Atlas) -> Option<Texture> {
        self.current[index(atlas)]
            .as_ref()
            .map(|texture| texture.texture.clone())
    }
}

/// Encodes the copy of `region`, of `texel` bytes a texel, from `staging` to `texture`.
///
/// `staging` holds the region's `w * h * texel` bytes at its offset, a multiple of `texel`, and the
/// region lies inside `texture`, whose format has `texel` bytes a texel.
pub(super) fn copy_region(
    blit: &ProtocolObject<dyn MTLBlitCommandEncoder>,
    staging: &ProtocolObject<dyn MTLBuffer>,
    texel: usize,
    region: &CopyRegion<'_>,
    texture: &ProtocolObject<dyn MTLTexture>,
) {
    let row_bytes = region.w as usize * texel;
    // SAFETY: the plan placed `region.data` at `region.offset` of the staging buffer, which was
    // written there before this command buffer was committed (`Staging::stage_into`) and holds
    // `row_bytes * h` bytes from it, so no byte past the buffer is read. The region lies inside the
    // texture: `plan_uploads` refuses an atlas region that does not, against the side the atlas has
    // after this frame's resize, and the texture is the frame's own for that atlas; a picture's
    // texture is made at its region's size. The offset is a multiple of 4, which is a multiple of
    // the texel size. Both objects outlive the command buffer, which retains them.
    unsafe {
        blit.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
            staging,
            region.offset as usize,
            row_bytes,
            row_bytes * region.h as usize,
            MTLSize {
                width: region.w as usize,
                height: region.h as usize,
                depth: 1,
            },
            texture,
            0,
            0,
            MTLOrigin {
                x: region.x as usize,
                y: region.y as usize,
                z: 0,
            },
        );
    }
}
