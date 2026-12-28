//! The two glyph atlas textures, grey (`R8Unorm`) and colour (`RGBA8Unorm_sRGB`), and the steps
//! that change them.
//!
//! The pixels can show what text was drawn, so a texture is zeroed before its last reference goes:
//! a replaced one in the frame that replaces it, a current one in the renderer's drop. A new one is
//! zeroed too, since Metal does not promise what it holds.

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

struct AtlasTexture {
    texture: Texture,
    side: u32,
}

/// The atlases, each with no texture until its first valid resize.
///
/// A resize puts its new texture in `staged`, and [`Atlases::commit_staged`] makes it current once
/// the command buffer is committed. A frame that fails to encode so leaves the old textures
/// current, and the drop still clears them.
#[derive(Default)]
pub(crate) struct Atlases {
    current: [Option<AtlasTexture>; 2],
    staged: [Option<AtlasTexture>; 2],
}

/// The position of `atlas` in every pair: grey, then colour.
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

/// A private texture that a shader samples and a render pass clears.
pub(super) fn sampled_texture(
    device: &Device,
    format: MTLPixelFormat,
    [width, height]: [u32; 2],
) -> Result<Texture, RenderError> {
    // SAFETY: the descriptor holds the size as a value, and Metal checks it when the texture is
    // made.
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

fn new_texture(device: &Device, atlas: Atlas, side: u32) -> Result<AtlasTexture, RenderError> {
    let texture = sampled_texture(device, pixel_format(atlas), [side, side])?;
    Ok(AtlasTexture { texture, side })
}

pub(super) fn encode_clear(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
) -> Result<(), RenderError> {
    encode_fill(command_buffer, texture, 0.0)
}

fn encode_fill(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
    value: f64,
) -> Result<(), RenderError> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: index 0 is one of the 8 colour attachments Metal has.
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
    pub(crate) fn new() -> Atlases {
        Atlases::default()
    }

    /// The texture the frame being encoded uses.
    fn in_frame(&self, atlas: Atlas) -> Option<&AtlasTexture> {
        let i = index(atlas);
        self.staged[i].as_ref().or(self.current[i].as_ref())
    }

    /// The colour bytes follow the grey ones in the staging buffer.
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

    /// Encodes the plans, before any pass that samples the atlases. `staging` holds the plans'
    /// regions at their offsets, `None` when there are none. Regions that overlap are copied by
    /// separate encoders: the texture is tracked, so Metal keeps their order.
    ///
    /// The caller ends the frame with [`Atlases::commit_staged`] or [`Atlases::discard_staged`].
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
            // Metal mostly hands out zeroed memory, which would hide a missing clear.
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

    /// Makes the staged textures current. The command buffer that uses them, and clears the old
    /// ones, was committed as `slot`'s. The old ones wait in `released` for its end.
    pub(super) fn commit_staged(&mut self, slot: usize, released: &mut Released) {
        for (current, staged) in self.current.iter_mut().zip(&mut self.staged) {
            if let Some(fresh) = staged.take()
                && let Some(old) = current.replace(fresh)
            {
                released.push_cleared(slot, old.texture);
            }
        }
    }

    /// For a frame that was not committed: no GPU work touched the staged textures.
    pub(crate) fn discard_staged(&mut self) {
        self.staged = [None, None];
    }

    /// A staged texture is not among them. It holds nothing, as its frame was not committed.
    pub(super) fn textures(&self) -> impl Iterator<Item = &Texture> {
        self.current.iter().flatten().map(|atlas| &atlas.texture)
    }

    pub(crate) fn views(&self) -> [Option<AtlasView<'_>>; 2] {
        [Atlas::Grey, Atlas::Color].map(|atlas| {
            self.in_frame(atlas).map(|texture| AtlasView {
                texture: &texture.texture,
                side: texture.side,
            })
        })
    }

    #[cfg(test)]
    pub(crate) fn texture(&self, atlas: Atlas) -> Option<Texture> {
        self.current[index(atlas)]
            .as_ref()
            .map(|texture| texture.texture.clone())
    }
}

/// Copies `region` from `staging` to `texture`, whose format has `texel` bytes a texel.
pub(super) fn copy_region(
    blit: &ProtocolObject<dyn MTLBlitCommandEncoder>,
    staging: &ProtocolObject<dyn MTLBuffer>,
    texel: usize,
    region: &CopyRegion<'_>,
    texture: &ProtocolObject<dyn MTLTexture>,
) {
    let row_bytes = region.w as usize * texel;
    // SAFETY: `Staging::stage_into` wrote the region's `row_bytes * h` bytes at `region.offset`, so
    // no byte past the buffer is read. The region lies inside the texture: `plan_uploads` checks an
    // atlas region against the side after this frame's resize, and a picture's texture has its
    // region's size. The offset is a multiple of 4, and so of the texel size. The command buffer
    // retains both objects.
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
