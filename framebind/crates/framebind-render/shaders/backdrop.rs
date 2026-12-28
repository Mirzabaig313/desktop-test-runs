//! Composes the backdrop variant of a main-pass shader. Included by `build.rs` and by the crate's
//! tests.
//!
//! The glass pass draws what lies under a glass surface again into a target of its own. The picture
//! must equal the main pass's pixel for pixel, so the shader stays the same and only the map
//! between target and surface pixels is replaced: `surface_px` and `to_clip` of `common.wgsl`. The
//! target's corner comes from `surface_origin` of the push block.

/// Each `(name, main-pass shader)`. A kind that gains a main-pass shader needs one here. Pictures
/// are in [`BACKDROP_PICTURES`].
pub const BACKDROP_VARIANTS: [(&str, &str); 5] = [
    ("shadow_backdrop", "shadow_position"),
    ("quad_backdrop", "quad_position"),
    ("line_backdrop", "line"),
    ("glyph_backdrop", "glyph_position"),
    ("color_glyph_backdrop", "color_glyph_position"),
];

/// Each `(name, picture shader)`, for both colour forms. `compose.rs`'s `picture_source` composes
/// them on [`backdrop_prelude`].
pub const BACKDROP_PICTURES: [(&str, &str); 2] = [
    ("picture_backdrop", "picture_position"),
    ("picture_backdrop_srgb", "picture_position_srgb"),
];

/// `surface_px` as `common.wgsl` writes it.
const MAIN_SURFACE_PX: &str = "fn surface_px(position: vec2<f32>) -> vec2<f32> {
    return position;
}";

/// The corner is a whole pixel, so the sum is exact.
const BACKDROP_SURFACE_PX: &str = "fn surface_px(position: vec2<f32>) -> vec2<f32> {
    return position + pc.surface_origin;
}";

/// In both `to_clip`s, Vulkan's and Metal's.
const MAIN_VIEWPORT_SHARE: &str = "pixel / pc.viewport";

/// The inverse of [`BACKDROP_SURFACE_PX`]. The viewport is the target.
const BACKDROP_VIEWPORT_SHARE: &str = "(pixel - pc.surface_origin) / pc.viewport";

/// Panics unless `text` holds `old` exactly once. Otherwise the backdrop would silently draw with
/// the main pass's maths.
fn replace_once(text: &str, old: &str, new: &str, what: &str) -> String {
    assert_eq!(
        text.matches(old).count(),
        1,
        "{what} must hold this text exactly once and unchanged, since the backdrop variant \
         replaces it: {old}"
    );
    text.replacen(old, new, 1)
}

/// `prelude` is `common.wgsl` or its MSL form, with what else the shader includes.
pub fn backdrop_prelude(prelude: &str) -> String {
    let prelude = replace_once(prelude, MAIN_SURFACE_PX, BACKDROP_SURFACE_PX, "common.wgsl");
    replace_once(
        &prelude,
        MAIN_VIEWPORT_SHARE,
        BACKDROP_VIEWPORT_SHARE,
        "to_clip",
    )
}

/// The source of a backdrop variant. `body` is the main-pass shader.
pub fn backdrop_source(prelude: &str, body: &str) -> String {
    format!("{}\n{body}", backdrop_prelude(prelude))
}
