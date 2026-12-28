//! The two glyph atlas textures, grey (`R8Unorm`) and colour (`RGBA8Unorm_sRGB`), and the steps
//! that change them.
//!
//! They are in shared storage and the CPU writes them, while no frame that reads them runs
//! (`flow/mod.rs`). A copy on the GPU would need a blit encoder, for which its driver sets up 36 MB
//! more on a Mac (measured on an M4).
//!
//! The pixels can show what text was drawn, so a texture is zeroed before its last reference goes:
//! a replaced one in the frame that replaces it, a current one in the renderer's drop. A purge
//! zeroes one whose clear no frame has carried. A new one is zeroed too, since Metal does not
//! promise what it holds.

use std::ffi::c_void;
use std::ptr::NonNull;

use objc2::runtime::ProtocolObject;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLDevice, MTLLoadAction, MTLOrigin,
    MTLPixelFormat, MTLRegion, MTLRenderPassDescriptor, MTLSize, MTLStorageMode, MTLStoreAction,
    MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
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
/// current, and the drop still clears them. No frame draws after such a failure.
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

/// A texture that a shader samples and a render pass clears.
pub(super) fn sampled_texture(
    device: &Device,
    format: MTLPixelFormat,
    [width, height]: [u32; 2],
    storage: MTLStorageMode,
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
    descriptor.setStorageMode(storage);
    device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))
}

/// The most bytes that [`fill`] writes at once.
const STRIP_BYTES: usize = 64 << 10;

/// Writes `value` to every byte of `target`.
///
/// # Safety
/// No unfinished command buffer reads `target`.
unsafe fn fill(target: &AtlasTexture, atlas: Atlas, value: u8) {
    let row_bytes = target.side as usize * atlas.bytes_per_texel();
    let rows = (STRIP_BYTES / row_bytes).clamp(1, target.side as usize) as u32;
    let strip = vec![value; rows as usize * row_bytes];
    for y in (0..target.side).step_by(rows as usize) {
        let h = rows.min(target.side - y);
        let region = CopyRegion {
            x: 0,
            y,
            w: target.side,
            h,
            data: &strip[..h as usize * row_bytes],
            offset: 0,
        };
        // SAFETY: the region is `h` rows of the texture, and no command buffer reads it (this
        // function's contract).
        unsafe { write_region(target, atlas, &region) };
    }
}

/// Copies `region`'s bytes into `target`.
///
/// # Safety
/// `region` lies inside `target` and has the bytes for its size. No unfinished command buffer reads
/// `target`.
unsafe fn write_region(target: &AtlasTexture, atlas: Atlas, region: &CopyRegion<'_>) {
    let place = MTLRegion {
        origin: MTLOrigin {
            x: region.x as usize,
            y: region.y as usize,
            z: 0,
        },
        size: MTLSize {
            width: region.w as usize,
            height: region.h as usize,
            depth: 1,
        },
    };
    let bytes = NonNull::from(region.data).cast::<c_void>();
    let row_bytes = region.w as usize * atlas.bytes_per_texel();
    // SAFETY: Metal reads `h` rows of `row_bytes` bytes, which `data` has, and writes them inside
    // the texture, which is in shared storage (this function's contract).
    unsafe {
        target
            .texture
            .replaceRegion_mipmapLevel_withBytes_bytesPerRow(place, 0, bytes, row_bytes);
    }
}

fn new_texture(device: &Device, atlas: Atlas, side: u32) -> Result<AtlasTexture, RenderError> {
    let format = pixel_format(atlas);
    let texture = sampled_texture(device, format, [side, side], MTLStorageMode::Shared)?;
    Ok(AtlasTexture { texture, side })
}

pub(super) fn encode_clear(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
) -> Result<(), RenderError> {
    let pass = MTLRenderPassDescriptor::renderPassDescriptor();
    // SAFETY: index 0 is one of the 8 colour attachments Metal has.
    let attachment = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
    attachment.setTexture(Some(texture));
    attachment.setLoadAction(MTLLoadAction::Clear);
    attachment.setStoreAction(MTLStoreAction::Store);
    attachment.setClearColor(MTLClearColor {
        red: 0.0,
        green: 0.0,
        blue: 0.0,
        alpha: 0.0,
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

    pub(crate) fn plans<'a>(&self, uploads: &'a [TextureUpload]) -> [UploadPlan<'a>; 2] {
        [Atlas::Grey, Atlas::Color].map(|atlas| {
            let side = self.current[index(atlas)].as_ref().map(|t| t.side);
            plan_uploads(uploads, atlas, side, MAX_TEXTURE_SIDE_PX, 0)
        })
    }

    /// Carries out the plans, before the frame that samples the atlases is committed.
    ///
    /// The caller ends the frame with [`Atlases::commit_staged`] or [`Atlases::discard_staged`].
    ///
    /// # Safety
    /// When a plan has a step, no unfinished command buffer reads an atlas.
    pub(crate) unsafe fn write_uploads(
        &mut self,
        device: &Device,
        plans: &[UploadPlan<'_>; 2],
    ) -> Result<(), RenderError> {
        for (atlas, plan) in [Atlas::Grey, Atlas::Color].into_iter().zip(plans) {
            let i = index(atlas);
            if let Some(side) = plan.resize {
                let fresh = new_texture(device, atlas, side)?;
                // Metal mostly hands out zeroed memory, which would hide a missing clear.
                #[cfg(test)]
                // SAFETY: nothing has used the new texture.
                unsafe {
                    fill(&fresh, atlas, 0xff);
                }
                // SAFETY: nothing has used the new texture, and no command buffer reads the old one
                // (this function's contract).
                unsafe {
                    fill(&fresh, atlas, 0);
                    if let Some(old) = &self.current[i] {
                        fill(old, atlas, 0);
                    }
                }
                self.staged[i] = Some(fresh);
            } else if plan.clear
                && let Some(texture) = &self.current[i]
            {
                // SAFETY: as above.
                unsafe { fill(texture, atlas, 0) };
            }
            let Some(target) = self.in_frame(atlas) else {
                continue;
            };
            // In order, since a later region may overlap an earlier one.
            for region in &plan.regions {
                // SAFETY: `plan_uploads` checked the region and its bytes against the side after
                // this frame's resize, and no command buffer reads the texture.
                unsafe { write_region(target, atlas, region) };
            }
        }
        Ok(())
    }

    /// Zeroes each current texture that `uploads` clear or replace. The steps stay with the caller,
    /// and the frame that carries them zeroes again before it writes its glyphs.
    ///
    /// # Safety
    /// No unfinished command buffer reads an atlas.
    pub(super) unsafe fn zero_waiting(&self, uploads: &[TextureUpload]) {
        for (atlas, plan) in [Atlas::Grey, Atlas::Color]
            .into_iter()
            .zip(self.plans(uploads))
        {
            if (plan.clear || plan.resize.is_some())
                && let Some(texture) = &self.current[index(atlas)]
            {
                // SAFETY: no command buffer reads it (this function's contract).
                unsafe { fill(texture, atlas, 0) };
            }
        }
    }

    /// Zeroes the current textures and lets them go, for the renderer's drop.
    ///
    /// # Safety
    /// No unfinished command buffer reads an atlas.
    pub(super) unsafe fn zero_and_free(&mut self) {
        for atlas in [Atlas::Grey, Atlas::Color] {
            if let Some(texture) = self.current[index(atlas)].take() {
                // SAFETY: no command buffer reads it (this function's contract).
                unsafe { fill(&texture, atlas, 0) };
            }
        }
    }

    /// Makes the staged textures current. The command buffer that uses them was committed as
    /// `slot`'s. The old ones, zeroed already, wait in `released` for its end.
    pub(super) fn commit_staged(&mut self, slot: usize, released: &mut Released) {
        for (current, staged) in self.current.iter_mut().zip(&mut self.staged) {
            if let Some(fresh) = staged.take()
                && let Some(old) = current.replace(fresh)
            {
                released.push_cleared(slot, old.texture);
            }
        }
    }

    /// For a frame that was not committed. The staged textures hold its glyphs already, so they are
    /// zeroed before they go.
    pub(crate) fn discard_staged(&mut self) {
        for atlas in [Atlas::Grey, Atlas::Color] {
            if let Some(fresh) = self.staged[index(atlas)].take() {
                // SAFETY: only the frame that was not committed could have read it.
                unsafe { fill(&fresh, atlas, 0) };
            }
        }
    }

    /// A staged texture is not among them: a frame ends with none.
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
