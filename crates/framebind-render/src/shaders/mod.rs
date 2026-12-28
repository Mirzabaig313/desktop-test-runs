//! The SPIR-V that `build.rs` compiles from `shaders/*.wgsl`.

/// The SPIR-V of a pipeline. The entry points are `vs_main` and `fs_main`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShaderModuleWords {
    pub(crate) vertex: &'static [u32],
    pub(crate) fragment: &'static [u32],
}

/// Decodes SPIR-V at compile time, since `include_bytes!` does not guarantee the alignment of a
/// word.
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

/// The position variants compute their coordinates from the pixel's position and not by
/// interpolation. Their inputs are those of the base shaders.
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

/// The clamped variants also apply the clip in the vertex shader. Same inputs.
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

/// For a line that lies inside its clip, so it has no clip test.
pub(crate) const LINE_CLAMPED: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("line_clamped.vert.spv"),
    fragment: spirv!("line_clamped.frag.spv"),
};

/// The interior of an opaque quad. Writes its paint-order number as depth.
pub(crate) const OPAQUE: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("opaque.vert.spv"),
    fragment: spirv!("opaque.frag.spv"),
};

// The depth variants write the depth of the primitive's paint-order number
// (`pack::opaque::sequence_depth`). Quads, shadows, colour glyphs and lines read it from the
// instance, and grey glyphs from the push constants.

pub(crate) const QUAD_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("quad_depth.vert.spv"),
    fragment: spirv!("quad_depth.frag.spv"),
};

pub(crate) const SHADOW_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("shadow_depth.vert.spv"),
    fragment: spirv!("shadow_depth.frag.spv"),
};

pub(crate) const GLYPH_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("glyph_depth.vert.spv"),
    fragment: spirv!("glyph_depth.frag.spv"),
};

pub(crate) const COLOR_GLYPH_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("color_glyph_depth.vert.spv"),
    fragment: spirv!("color_glyph_depth.frag.spv"),
};

pub(crate) const LINE_CLAMPED_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("line_clamped_depth.vert.spv"),
    fragment: spirv!("line_clamped_depth.frag.spv"),
};

/// With the clip test, for a line that crosses its clip.
pub(crate) const LINE_DEPTH: ShaderModuleWords = ShaderModuleWords {
    vertex: spirv!("line_depth.vert.spv"),
    fragment: spirv!("line_depth.frag.spv"),
};

#[cfg(any(test, feature = "glass"))]
pub(crate) mod glass;

mod pictures;

pub(crate) use self::pictures::PictureForm;
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) use self::pictures::{SRGB, UNORM};

#[cfg(test)]
mod tests;
