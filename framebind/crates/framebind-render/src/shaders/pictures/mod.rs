//! SPIR-V of the picture shaders (`shaders/picture*.wgsl`), composed by `build.rs` through
//! `shaders/compose.rs`'s `picture_source`: the four variants of each glyph-like kind in each
//! colour form. Each takes `PictureInstance` as its instance inputs (the depth variant also its
//! paint-order number, as location 6 at byte 68), the push block of `common.wgsl` with the slot
//! texture's width and height as `atlas_size`, pushed to the vertex stage alone, and the glyph
//! atlases' descriptor set layout: the slot texture at binding 0, the nearest sampler at 1 and the
//! linear sampler at 2. `atlas_size` belongs to the bound slot texture, so the push block is
//! pushed again each time another slot's set is bound, not once per pipeline as for the glyph
//! atlases.

use super::{ShaderModuleWords, to_words};

/// How a slot's texture holds its texels and where their sRGB decode happens: the two colour
/// forms of the picture shaders. The Vulkan backend draws form S only under
/// `RendererStage::PictureSrgbTexture`, a lab stage; the reference draws form U unless a test asks
/// for form S.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PictureForm {
    /// `R8G8B8A8_UNORM`: the sampler filters the premultiplied encoded bytes, and the shader
    /// divides by alpha, decodes and multiplies by alpha again.
    #[default]
    Unorm,
    /// `R8G8B8A8_SRGB`: the sampler decodes each texel's colour channels before it filters,
    /// and the shader decodes nothing. The lab's.
    #[cfg(any(test, feature = "lab"))]
    Srgb,
}

impl PictureForm {
    /// The four picture shaders of this form.
    #[cfg_attr(
        target_os = "ios",
        expect(
            dead_code,
            reason = "on iOS the Vulkan backend, its only caller, is not built"
        )
    )]
    pub(crate) const fn shaders(self) -> PictureShaders {
        match self {
            PictureForm::Unorm => UNORM,
            #[cfg(any(test, feature = "lab"))]
            PictureForm::Srgb => SRGB,
        }
    }
}

/// The four picture shaders of one colour form.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PictureShaders {
    /// `picture.wgsl`: the coordinates interpolated from the vertices.
    pub(crate) interpolated: ShaderModuleWords,
    /// `picture_position.wgsl`: the coordinates computed from the fragment's position.
    pub(crate) position: ShaderModuleWords,
    /// `picture_clamped.wgsl`: the position variant with the clip applied in the vertex stage.
    pub(crate) clamped: ShaderModuleWords,
    /// Pass B's depth variant of `picture_clamped.wgsl` (`picture_depth.wgsl`).
    pub(crate) depth: ShaderModuleWords,
}

/// Form U, for an `R8G8B8A8_UNORM` slot texture of premultiplied sRGB-encoded bytes: the
/// fragment stage divides the filtered sample by its alpha, decodes it and multiplies again
/// (`picture_decode.wgsl`).
pub(crate) const UNORM: PictureShaders = PictureShaders {
    interpolated: ShaderModuleWords {
        vertex: spirv!("picture.vert.spv"),
        fragment: spirv!("picture.frag.spv"),
    },
    position: ShaderModuleWords {
        vertex: spirv!("picture_position.vert.spv"),
        fragment: spirv!("picture_position.frag.spv"),
    },
    clamped: ShaderModuleWords {
        vertex: spirv!("picture_clamped.vert.spv"),
        fragment: spirv!("picture_clamped.frag.spv"),
    },
    depth: ShaderModuleWords {
        vertex: spirv!("picture_depth.vert.spv"),
        fragment: spirv!("picture_depth.frag.spv"),
    },
};

/// Form S, for an `R8G8B8A8_SRGB` slot texture, which decodes each texel before the filter: the
/// same files composed without the decode, so the sample is the colour.
#[cfg(any(test, feature = "lab"))]
pub(crate) const SRGB: PictureShaders = PictureShaders {
    interpolated: ShaderModuleWords {
        vertex: spirv!("picture_srgb.vert.spv"),
        fragment: spirv!("picture_srgb.frag.spv"),
    },
    position: ShaderModuleWords {
        vertex: spirv!("picture_position_srgb.vert.spv"),
        fragment: spirv!("picture_position_srgb.frag.spv"),
    },
    clamped: ShaderModuleWords {
        vertex: spirv!("picture_clamped_srgb.vert.spv"),
        fragment: spirv!("picture_clamped_srgb.frag.spv"),
    },
    depth: ShaderModuleWords {
        vertex: spirv!("picture_depth_srgb.vert.spv"),
        fragment: spirv!("picture_depth_srgb.frag.spv"),
    },
};

#[cfg(test)]
mod tests;
