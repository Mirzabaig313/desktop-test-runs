//! How the Metal shaders' WGSL source is composed. Included by `build.rs` (`#[path]`, which
//! writes the MSL) and by the Metal backend's tests, so the build and the tests read the same
//! text. It names no naga type: WGSL has no includes, so composing is text.

/// The five shaders translated to MSL, without extension, in the ring's kind order: shadow,
/// quad, line, glyph, colour glyph. They are the position variants (`line.wgsl` has none).
pub const MSL_SHADERS: [&str; 5] = [
    "shadow_position",
    "quad_position",
    "line",
    "glyph_position",
    "color_glyph_position",
];

/// The picture shaders translated to MSL: the position variant in form U and in form S (names
/// from `compose.rs`'s `PICTURE_VARIANTS`). No Metal pipeline draws them: only the tests compile
/// them, and [`MSL_SHADERS`] makes the pipelines.
pub const MSL_PICTURE_SHADERS: [&str; 2] = ["picture_position", "picture_position_srgb"];

/// `to_clip` as `common.wgsl` writes it. The MSL prelude replaces this text, so it must match
/// the file exactly.
pub const VULKAN_TO_CLIP: &str = "fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(pixel / pc.viewport * 2.0 - 1.0, 0.0, 1.0);
}";

/// `to_clip` for Metal: the same x and the negated y. Metal's clip space is y-up, while the
/// fragment position (`@builtin(position)`, origin top left, y down) is the same in both APIs,
/// so only the clip y changes. Negation is exact in `f32`, so the fragment positions match
/// Vulkan's exactly.
pub const METAL_TO_CLIP: &str = "fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
    let clip = pixel / pc.viewport * 2.0 - 1.0;
    return vec4<f32>(clip.x, -clip.y, 0.0, 1.0);
}";

/// `common` (`common.wgsl`) with its `to_clip` replaced by [`METAL_TO_CLIP`]. Panics when
/// `common` does not hold [`VULKAN_TO_CLIP`] exactly once: an edit to `to_clip` in
/// `common.wgsl` would otherwise draw Metal's frames upside down without an error.
pub fn msl_prelude(common: &str) -> String {
    assert_eq!(
        common.matches(VULKAN_TO_CLIP).count(),
        1,
        "common.wgsl must hold the text of to_clip exactly once and unchanged: the MSL prelude \
         replaces it with the y-flipped to_clip"
    );
    common.replacen(VULKAN_TO_CLIP, METAL_TO_CLIP, 1)
}
