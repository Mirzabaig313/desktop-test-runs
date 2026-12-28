//! Composes the WGSL of the Metal shaders. Included by `build.rs` and by the Metal backend's tests.

/// The shaders translated to MSL: shadow, quad, line, glyph and colour glyph.
pub const MSL_SHADERS: [&str; 5] = [
    "shadow_position",
    "quad_position",
    "line",
    "glyph_position",
    "color_glyph_position",
];

/// The picture shaders translated to MSL. The backend draws with form U; only tests compile form S.
pub const MSL_PICTURE_SHADERS: [&str; 2] = ["picture_position", "picture_position_srgb"];

/// `to_clip` as `common.wgsl` writes it.
pub const VULKAN_TO_CLIP: &str = "fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(pixel / pc.viewport * 2.0 - 1.0, 0.0, 1.0);
}";

/// `to_clip` for Metal, whose clip space is y-up. Negation is exact in `f32`, so the fragment
/// positions equal Vulkan's.
pub const METAL_TO_CLIP: &str = "fn to_clip(pixel: vec2<f32>) -> vec4<f32> {
    let clip = pixel / pc.viewport * 2.0 - 1.0;
    return vec4<f32>(clip.x, -clip.y, 0.0, 1.0);
}";

/// `common.wgsl` with [`METAL_TO_CLIP`].
///
/// # Panics
/// When `common` does not hold [`VULKAN_TO_CLIP`] exactly once. Metal would otherwise draw upside
/// down.
pub fn msl_prelude(common: &str) -> String {
    assert_eq!(
        common.matches(VULKAN_TO_CLIP).count(),
        1,
        "common.wgsl must hold the text of to_clip exactly once and unchanged: the MSL prelude \
         replaces it with the y-flipped to_clip"
    );
    common.replacen(VULKAN_TO_CLIP, METAL_TO_CLIP, 1)
}
