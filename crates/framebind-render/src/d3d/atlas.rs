//! The two glyph atlas textures (grey `R8_UNORM`, colour `R8G8B8A8_UNORM_SRGB`, which decodes the
//! straight sRGB texels on a load) and the steps that change them: a new texture, a clear, and the
//! regions, written with `UpdateSubresource` straight from the upload's bytes. Direct3D copies them
//! before the call returns, so the bytes are wiped when the upload drops, and no staging buffer of our
//! own holds a glyph.
//!
//! A new texture holds whatever its memory held ("ID3D11Device::CreateTexture2D": without initial
//! data the contents are undefined), so it is cleared to zero first: the plan's model is a texture of
//! zeros. A texture is cleared again before its last reference goes, so glyph pixels never reach
//! freed memory: Direct3D frees a resource only after the GPU work queued before its release.

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
};

use super::device::Gpu;
use super::output::{clear_view, new_texture, target_view, texture_desc};
use super::{call_error, made};
use crate::backend::{Atlas, RenderError, TextureUpload};
use crate::upload_plan::{CopyRegion, UploadPlan, plan_uploads};

/// A sampled texture of the backend: the texture, the view the shaders read, the view a clear
/// writes, and its width and height in texels.
pub(crate) struct Sampled {
    pub(crate) texture: ID3D11Texture2D,
    pub(crate) view: ID3D11ShaderResourceView,
    pub(crate) target: ID3D11RenderTargetView,
    pub(crate) size: [u32; 2],
}

/// The view a shader reads `texture` through, in its own format.
pub(crate) fn shader_view(
    gpu: &Gpu,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11ShaderResourceView, RenderError> {
    let mut view = None;
    // SAFETY: the texture is live and was made with the shader resource bind flag; the out pointer
    // outlives the call; no description makes a view of the whole texture in its format.
    unsafe {
        gpu.device
            .CreateShaderResourceView(texture, None, Some(&mut view))
    }
    .map_err(call_error)?;
    made(view)
}

/// The bind flags of a sampled texture: the shaders read it and a clear writes it.
pub(crate) const SAMPLED_BIND: u32 =
    (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32;

impl Sampled {
    /// The views of `texture`, `size` texels.
    pub(crate) fn of(
        gpu: &Gpu,
        texture: ID3D11Texture2D,
        size: [u32; 2],
    ) -> Result<Sampled, RenderError> {
        let view = shader_view(gpu, &texture)?;
        let target = target_view(gpu, &texture)?;
        Ok(Sampled {
            texture,
            view,
            target,
            size,
        })
    }

    /// Queues a clear of every texel to zero, then lets the texture go.
    pub(crate) fn clear_and_release(self, gpu: &Gpu) {
        clear_view(gpu, &self.target);
    }
}

/// The grey and the colour atlas, each with no texture until its first valid resize (index 0 grey,
/// 1 colour).
#[derive(Default)]
pub(crate) struct Atlases {
    textures: [Option<Sampled>; 2],
}

/// The position of `atlas` in a pair ordered grey, then colour.
pub(crate) fn index(atlas: Atlas) -> usize {
    match atlas {
        Atlas::Grey => 0,
        Atlas::Color => 1,
    }
}

fn format(atlas: Atlas) -> DXGI_FORMAT {
    match atlas {
        Atlas::Grey => DXGI_FORMAT_R8_UNORM,
        Atlas::Color => DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    }
}

impl Atlases {
    /// The plans of both atlases for one frame's `uploads`, with `max_side` the device's largest
    /// texture. The plan's staging offsets are not read: each region is written from its own bytes.
    pub(crate) fn plans<'a>(
        &self,
        uploads: &'a [TextureUpload],
        max_side: u32,
    ) -> [UploadPlan<'a>; 2] {
        let side = |atlas: Atlas| self.textures[index(atlas)].as_ref().map(|t| t.size[0]);
        [Atlas::Grey, Atlas::Color]
            .map(|atlas| plan_uploads(uploads, atlas, side(atlas), max_side, 0))
    }

    /// Carries out both plans: for a resize a new texture, cleared, in place of the old one, which is
    /// cleared before it goes; for a clear, a clear; then each region, in order (a later one that
    /// overlaps an earlier one writes over it, as the queue runs them in order).
    ///
    /// # Errors
    /// `Device` when Direct3D makes no texture or view: the frame fails.
    pub(crate) fn apply(
        &mut self,
        gpu: &Gpu,
        plans: &[UploadPlan<'_>; 2],
    ) -> Result<(), RenderError> {
        for (atlas, plan) in [Atlas::Grey, Atlas::Color].into_iter().zip(plans) {
            let slot = &mut self.textures[index(atlas)];
            if let Some(side) = plan.resize {
                let desc = texture_desc(format(atlas), [side, side], SAMPLED_BIND, false);
                let fresh = Sampled::of(gpu, new_texture(gpu, &desc)?, [side, side])?;
                clear_view(gpu, &fresh.target);
                if let Some(old) = slot.replace(fresh) {
                    old.clear_and_release(gpu);
                }
            } else if plan.clear
                && let Some(texture) = slot.as_ref()
            {
                clear_view(gpu, &texture.target);
            }
            if let Some(texture) = slot.as_ref() {
                for region in &plan.regions {
                    write_region(gpu, &texture.texture, atlas.bytes_per_texel(), region);
                }
            }
        }
        Ok(())
    }

    /// The atlases a frame samples, grey first, each with its side.
    pub(crate) fn views(&self) -> [Option<(&ID3D11ShaderResourceView, u32)>; 2] {
        [0, 1].map(|i| self.textures[i].as_ref().map(|t| (&t.view, t.size[0])))
    }

    /// Queues a clear of both textures and lets them go: the drop's step.
    pub(crate) fn clear_and_release(&mut self, gpu: &Gpu) {
        for texture in self.textures.iter_mut().filter_map(Option::take) {
            texture.clear_and_release(gpu);
        }
    }
}

/// Writes `region`, of `texel` bytes a texel, into `texture` from the region's own bytes.
///
/// The plan keeps only a region that lies inside the atlas after this frame's resize and whose bytes
/// are `w * h * texel` long.
pub(crate) fn write_region(
    gpu: &Gpu,
    texture: &ID3D11Texture2D,
    texel: usize,
    region: &CopyRegion<'_>,
) {
    let target = D3D11_BOX {
        left: region.x,
        top: region.y,
        front: 0,
        right: region.x + region.w,
        bottom: region.y + region.h,
        back: 1,
    };
    let row_bytes = region.w as usize * texel;
    debug_assert_eq!(region.data.len(), row_bytes * region.h as usize);
    // SAFETY: the box lies inside the texture's level 0 (the plan's check, above), and the source
    // holds `h` rows of `row_bytes`, which Direct3D copies before the call returns; the texture is a
    // default-usage texture on the context the renderer alone uses.
    unsafe {
        gpu.context.UpdateSubresource(
            texture,
            0,
            Some(&target),
            region.data.as_ptr().cast(),
            row_bytes as u32,
            0,
        );
    }
}
