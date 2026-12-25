//! SPIR-V for the five pipelines, the four position variants, the five clamped variants, the
//! flat opaque rectangle, pass B's six depth-writing variants and the glass pass's shaders
//! (`glass.rs`), compiled from `shaders/*.wgsl` by `build.rs` (SPIR-V 1.3, Vulkan 1.1 core only).
//! The picture shaders' words, in both colour forms, are in `pictures/`.

/// SPIR-V words of one pipeline's shader stages. Both stages use the entry
/// point name `vs_main` / `fs_main`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShaderModuleWords {
    pub(crate) vertex: &'static [u32],
    pub(crate) fragment: &'static [u32],
}

/// Decodes little-endian SPIR-V bytes into words at compile time, which also
/// sidesteps the 4-byte alignment `include_bytes!` doesn't guarantee.
const fn to_words<const N: usize>(bytes: &[u8]) -> [u32; N] {
    assert!(
        bytes.len() == N * 4,
        "SPIR-V length is not a whole number of words"
    );
    let mut words = [0u32; N];
    let mut i = 0;
    while i < N {
        words[i] = u32::from_le_bytes([
            bytes[4 * i],
            bytes[4 * i + 1],
            bytes[4 * i + 2],
            bytes[4 * i + 3],
        ]);
        i += 1;
    }
    words
}

macro_rules! spirv {
    ($file:literal) => {{
        const BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/", $file));
        const WORDS: [u32; BYTES.len() / 4] = to_words(BYTES);
        &WORDS
    }};
}

pub(crate) const SHADOW: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("shadow.vert.spv"),
    fragment: spirv!("shadow.frag.spv"),
};

pub(crate) const QUAD: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("quad.vert.spv"),
    fragment: spirv!("quad.frag.spv"),
};

pub(crate) const LINE: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("line.vert.spv"),
    fragment: spirv!("line.frag.spv"),
};

pub(crate) const GLYPH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glyph.vert.spv"),
    fragment: spirv!("glyph.frag.spv"),
};

pub(crate) const COLOR_GLYPH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("color_glyph.vert.spv"),
    fragment: spirv!("color_glyph.frag.spv"),
};

/// The position variants (`*_position.wgsl`): the same maths as the shader of the same name,
/// with the coordinates computed from the fragment's position instead of interpolated. Same
/// instance inputs, same push constants, same descriptor sets as their bases.
pub(crate) const SHADOW_POSITION: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("shadow_position.vert.spv"),
    fragment: spirv!("shadow_position.frag.spv"),
};

pub(crate) const QUAD_POSITION: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("quad_position.vert.spv"),
    fragment: spirv!("quad_position.frag.spv"),
};

pub(crate) const GLYPH_POSITION: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glyph_position.vert.spv"),
    fragment: spirv!("glyph_position.frag.spv"),
};

pub(crate) const COLOR_GLYPH_POSITION: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("color_glyph_position.vert.spv"),
    fragment: spirv!("color_glyph_position.frag.spv"),
};

/// The clamped variants (`*_clamped.wgsl`): the position variants' maths with the clip applied in
/// the vertex stage (each corner clamped to the clip snapped to whole pixels) and no clip test in
/// the fragment stage. Same instance inputs, push constants and descriptor sets as the position
/// variants.
pub(crate) const SHADOW_CLAMPED: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("shadow_clamped.vert.spv"),
    fragment: spirv!("shadow_clamped.frag.spv"),
};

pub(crate) const QUAD_CLAMPED: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("quad_clamped.vert.spv"),
    fragment: spirv!("quad_clamped.frag.spv"),
};

pub(crate) const GLYPH_CLAMPED: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glyph_clamped.vert.spv"),
    fragment: spirv!("glyph_clamped.frag.spv"),
};

pub(crate) const COLOR_GLYPH_CLAMPED: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("color_glyph_clamped.vert.spv"),
    fragment: spirv!("color_glyph_clamped.frag.spv"),
};

/// The clamped line (`line_clamped.wgsl`): `line.wgsl`'s maths with no clip test and no `clip`
/// output, for a line whose drawn extent lies inside its clip. Same instance inputs and push
/// constants as `LINE`.
pub(crate) const LINE_CLAMPED: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("line_clamped.vert.spv"),
    fragment: spirv!("line_clamped.frag.spv"),
};

/// The flat opaque rectangle (`opaque.wgsl`, stage 2): the interior of an opaque quad, drawn
/// from an `OpaqueInstance` with its paint-order number as depth and the fill as the colour. Same
/// push constants as the others and no descriptor set.
pub(crate) const OPAQUE: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("opaque.vert.spv"),
    fragment: spirv!("opaque.frag.spv"),
};

// Pass B's six depth-writing variants (`*_depth.wgsl`, stage 2): the shader named in each doc
// with a vertex stage that also writes the depth of the primitive's paint-order number, `1 - 2 *
// number / 65,535` (`sequence_depth` in `src/pack/opaque/mod.rs`). Pass B tests depth with LESS and
// writes none, so a primitive is drawn only where it is later than every interior drawn before
// it. The fragment stage is the base's. The quad, shadow, colour glyph and the two lines read
// the number from a vertex attribute after the base's, at the instance's `sequence` offset;
// the grey glyph reads `sequence_base` of the push constants. Same push constants and
// descriptor sets as the base.

/// `quad_clamped.wgsl` with a depth.
pub(crate) const QUAD_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("quad_depth.vert.spv"),
    fragment: spirv!("quad_depth.frag.spv"),
};

/// `shadow_clamped.wgsl` with a depth.
pub(crate) const SHADOW_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("shadow_depth.vert.spv"),
    fragment: spirv!("shadow_depth.frag.spv"),
};

/// `glyph_clamped.wgsl` with a depth from the push constants.
pub(crate) const GLYPH_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glyph_depth.vert.spv"),
    fragment: spirv!("glyph_depth.frag.spv"),
};

/// `color_glyph_clamped.wgsl` with a depth.
pub(crate) const COLOR_GLYPH_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("color_glyph_depth.vert.spv"),
    fragment: spirv!("color_glyph_depth.frag.spv"),
};

/// `line_clamped.wgsl` with a depth: a line that lies inside its clip, no clip test.
pub(crate) const LINE_CLAMPED_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("line_clamped_depth.vert.spv"),
    fragment: spirv!("line_clamped_depth.frag.spv"),
};

/// `line.wgsl` with a depth: a line that crosses its clip keeps the clip test and its `discard`.
pub(crate) const LINE_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("line_depth.vert.spv"),
    fragment: spirv!("line_depth.frag.spv"),
};

#[cfg(any(test, feature = "glass"))]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Vulkan does not run the glass pass: only the tests read its words"
    )
)]
mod glass;

mod pictures;

pub(crate) use self::pictures::PictureForm;
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) use self::pictures::{SRGB, UNORM};

#[cfg(test)]
mod tests;
