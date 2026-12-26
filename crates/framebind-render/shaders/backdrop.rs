//! How the backdrop variant of a main-pass shader is composed. Included by `build.rs` (`#[path]`,
//! which compiles the words and, on Apple targets, the MSL) and by the crate's tests, so both read
//! the same source. WGSL has no includes, so composing is text.
//!
//! The glass pass draws what lies under a glass surface again into a target of its own, the page
//! (`src/draw_plan/glass/mod.rs`), pixel for pixel as the main pass draws it: with the same vertex and
//! fragment maths, in surface pixels. Only where the target's corner lies on the surface differs.
//! Two functions of `common.wgsl` hold that map, and both are replaced: `surface_px` (from a
//! fragment's position to surface px) and `to_clip` (from surface px to clip space). The corner comes
//! from the push block's `surface_origin`, which no main-pass shader reads, so a backdrop variant's
//! fragment stage reads the push block too.

/// The backdrop variants, each `(name, main-pass shader)`: the position shader of each kind but the picture
/// ([`BACKDROP_PICTURES`]). A kind that gains a main-pass shader needs one here.
pub const BACKDROP_VARIANTS: [(&str, &str); 5] = [
    ("shadow_backdrop", "shadow_position"),
    ("quad_backdrop", "quad_position"),
    ("line_backdrop", "line"),
    ("glyph_backdrop", "glyph_position"),
    ("color_glyph_backdrop", "color_glyph_position"),
];

/// The picture's backdrop variants, each `(name, picture shader)`: the position shader in form U and in form
/// S, composed by `compose.rs`'s `picture_source` on [`backdrop_prelude`] of `common.wgsl`.
pub const BACKDROP_PICTURES: [(&str, &str); 2] = [
    ("picture_backdrop", "picture_position"),
    ("picture_backdrop_srgb", "picture_position_srgb"),
];

/// `surface_px` as `common.wgsl` writes it, for the main pass: the position as it is.
const MAIN_SURFACE_PX: &str = "fn surface_px(position: vec2<f32>) -> vec2<f32> {
    return position;
}";

/// `surface_px` for the backdrop: the target's pixel from the surface position of the target's
/// corner, a whole pixel, so the result is exact.
const BACKDROP_SURFACE_PX: &str = "fn surface_px(position: vec2<f32>) -> vec2<f32> {
    return position + pc.surface_origin;
}";

/// The surface pixel over the viewport, which both `to_clip`s (Vulkan's and Metal's) start from.
const MAIN_VIEWPORT_SHARE: &str = "pixel / pc.viewport";

/// The same for the backdrop, whose viewport is its target: the inverse of [`BACKDROP_SURFACE_PX`],
/// over the target's size.
const BACKDROP_VIEWPORT_SHARE: &str = "(pixel - pc.surface_origin) / pc.viewport";

/// `text` with its one `old` replaced by `new`. Panics when `text` does not hold `old` exactly
/// once: an edit to it would otherwise draw the backdrop with the main pass's maths.
fn replace_once(text: &str, old: &str, new: &str, what: &str) -> String {
    assert_eq!(
        text.matches(old).count(),
        1,
        "{what} must hold this text exactly once and unchanged, since the backdrop variant \
         replaces it: {old}"
    );
    text.replacen(old, new, 1)
}

/// `prelude`, the main pass's (`common.wgsl`, or its MSL form with the y flip, and what else a shader
/// includes), with the two maps replaced.
pub fn backdrop_prelude(prelude: &str) -> String {
    let prelude = replace_once(prelude, MAIN_SURFACE_PX, BACKDROP_SURFACE_PX, "common.wgsl");
    replace_once(
        &prelude,
        MAIN_VIEWPORT_SHARE,
        BACKDROP_VIEWPORT_SHARE,
        "to_clip",
    )
}

/// The source of a backdrop variant: [`backdrop_prelude`] of `prelude`, then `body`, the main-pass shader as
/// it is.
pub fn backdrop_source(prelude: &str, body: &str) -> String {
    format!("{}\n{body}", backdrop_prelude(prelude))
}
