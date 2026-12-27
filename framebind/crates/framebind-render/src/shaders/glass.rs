//! SPIR-V of the glass pass: the shrink of a page, the blur's passes down and up, the backdrop variant of
//! each kind's position shader, and the glass surface, for the colour-only pass and for pass B. A build
//! without the `glass` feature embeds none of it.

use super::{PictureForm, ShaderModuleWords, to_words};

/// The pass that shrinks a page to half size (`blur_shrink.wgsl`).
pub(crate) const BLUR_SHRINK: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("blur_shrink.vert.spv"),
    fragment: spirv!("blur_shrink.frag.spv"),
};

/// The down pass of the blur (`blur_down.wgsl`).
pub(crate) const BLUR_DOWN: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("blur_down.vert.spv"),
    fragment: spirv!("blur_down.frag.spv"),
};

/// The up pass of the blur (`blur_up.wgsl`).
pub(crate) const BLUR_UP: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("blur_up.vert.spv"),
    fragment: spirv!("blur_up.frag.spv"),
};

/// The glass surface (`glass.wgsl`), drawn in the main pass. Its push block is the others', with the
/// backdrop target's size where a glyph has its atlas's, and its set holds the target at binding 0 and
/// the linear sampler at 2, as the atlas set does, then the light blur at 3 and the wide blurs at 4.
pub(crate) const GLASS: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glass.vert.spv"),
    fragment: spirv!("glass.frag.spv"),
};

/// [`GLASS`] with the depth of the surface's paint-order number, for pass B (`glass_depth.wgsl`). Its
/// instance inputs and its set are the same; the number comes from the push constants.
pub(crate) const GLASS_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glass_depth.vert.spv"),
    fragment: spirv!("glass_depth.frag.spv"),
};

/// The picture's backdrop variant in colour form `form` (`shaders/backdrop.rs`). It takes the picture
/// shader's instance inputs and descriptor set, with the slot's texture; its fragment stage reads the push
/// block too, as every other variant's does.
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

/// The backdrop variants of the other kinds (`shaders/backdrop.rs`), in the kinds' draw order: shadow, quad, line,
/// glyph, colour glyph. Each takes its base's instance inputs and descriptor set; its fragment stage
/// reads the push block too, so its pipeline layout's range covers both stages.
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
