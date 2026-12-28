//! The SPIR-V of the picture shaders.
//!
//! They use the descriptor set layout of the glyph atlases, with the slot's texture at binding 0.
//! Its size goes into `atlas_size`, so the push constants change with every slot.

use super::{ShaderModuleWords, to_words};

/// Where a picture's texels are decoded from sRGB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PictureForm {
    /// In the shader, from an `R8G8B8A8_UNORM` texture: it divides the filtered sample by alpha,
    /// decodes it and multiplies again.
    #[default]
    Unorm,
    /// By the sampler, from an `R8G8B8A8_SRGB` texture, before it filters.
    #[cfg(any(test, feature = "lab"))]
    Srgb,
}

impl PictureForm {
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct PictureShaders {
    /// Interpolates the coordinates.
    pub(crate) interpolated: ShaderModuleWords,
    /// Computes the coordinates from the pixel's position.
    pub(crate) position: ShaderModuleWords,
    /// The position variant with the clip applied in the vertex shader.
    pub(crate) clamped: ShaderModuleWords,
    /// The clamped variant with depth.
    pub(crate) depth: ShaderModuleWords,
}

/// See [`PictureForm::Unorm`].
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

/// See [`PictureForm::Srgb`].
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
