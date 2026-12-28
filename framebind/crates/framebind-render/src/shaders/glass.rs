//! The SPIR-V of the glass pass.

use super::{PictureForm, ShaderModuleWords, to_words};

/// Shrinks a page to half size.
pub(crate) const BLUR_SHRINK: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("blur_shrink.vert.spv"),
    fragment: spirv!("blur_shrink.frag.spv"),
};

/// One blur pass down.
pub(crate) const BLUR_DOWN: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("blur_down.vert.spv"),
    fragment: spirv!("blur_down.frag.spv"),
};

/// One blur pass up.
pub(crate) const BLUR_UP: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("blur_up.vert.spv"),
    fragment: spirv!("blur_up.frag.spv"),
};

/// The glass surface in the main pass. The backdrop target is at binding 0, the linear sampler at
/// 2, the light blur at 3 and the wide blurs at 4. The push constants hold the target's size as
/// `atlas_size`.
pub(crate) const GLASS: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glass.vert.spv"),
    fragment: spirv!("glass.frag.spv"),
};

/// [`GLASS`] with depth. The paint-order number comes from the push constants.
pub(crate) const GLASS_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glass_depth.vert.spv"),
    fragment: spirv!("glass_depth.frag.spv"),
};

/// The picture shader for backdrops. Its fragment stage reads the push constants too.
pub(crate) const fn picture_backdrop(form: PictureForm) -> ShaderModuleWords {
    match form {
        PictureForm::Unorm => PICTURE_BACKDROP_UNORM,
        #[cfg(any(test, feature = "lab"))]
        PictureForm::Srgb => PICTURE_BACKDROP_SRGB,
    }
}

const PICTURE_BACKDROP_UNORM: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("picture_backdrop.vert.spv"),
    fragment: spirv!("picture_backdrop.frag.spv"),
};

#[cfg(any(test, feature = "lab"))]
const PICTURE_BACKDROP_SRGB: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("picture_backdrop_srgb.vert.spv"),
    fragment: spirv!("picture_backdrop_srgb.frag.spv"),
};

/// The shaders for backdrops, in draw order: shadow, quad, line, glyph, colour glyph. Their
/// fragment stages read the push constants too, so the push constant range must cover both stages.
pub(crate) const BACKDROP: [ShaderModuleWords; 5] = [
    ShaderModuleWords {
        vertex: spirv!("shadow_backdrop.vert.spv"),
        fragment: spirv!("shadow_backdrop.frag.spv"),
    },
    ShaderModuleWords {
        vertex: spirv!("quad_backdrop.vert.spv"),
        fragment: spirv!("quad_backdrop.frag.spv"),
    },
    ShaderModuleWords {
        vertex: spirv!("line_backdrop.vert.spv"),
        fragment: spirv!("line_backdrop.frag.spv"),
    },
    ShaderModuleWords {
        vertex: spirv!("glyph_backdrop.vert.spv"),
        fragment: spirv!("glyph_backdrop.frag.spv"),
    },
    ShaderModuleWords {
        vertex: spirv!("color_glyph_backdrop.vert.spv"),
        fragment: spirv!("color_glyph_backdrop.frag.spv"),
    },
];
