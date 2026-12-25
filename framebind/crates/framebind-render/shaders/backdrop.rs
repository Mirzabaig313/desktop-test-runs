//! How the backdrop variant of a main-pass shader is composed. Included by `build.rs` (`#[path]`,
//! which compiles the words and, on Apple targets, the MSL) and by the crate's tests, so both read
//! the same source. WGSL has no includes, so composing is text.
//!
//! The glass pass draws what lies under a glass surface again, at half size, into the surface's
//! place in a backdrop target (`src/draw_plan/glass/mod.rs`). It draws with the same vertex and
//! fragment maths as the main pass, in surface pixels; only the map between the target's pixels and
//! the surface's differs. Two functions of `common.wgsl` hold that map, and both are replaced:
//! `surface_px` (from a fragment's position to surface px) and `to_clip` (from surface px to clip
//! space). The numbers come from the push block's last four words, which no main-pass shader reads,
//! so a backdrop variant's fragment stage reads the push block too.
//!
//! A target pixel covers four surface pixels and is drawn at the centre of the first, so each shape
//! covers it as it covers that surface pixel: opaque shapes that meet leave no seam. What is
//! thinner than a target pixel would then be drawn at double its weight or not at all, by the row
//! it lies on, and glass would flicker as a list scrolls under it. So a thin quad or line is
//! widened to one target pixel and faded by the share of it that it fills ([`KEEP_THIN_QUAD`],
//! [`KEEP_THIN_LINE`]), and a glyph draws the mean of the four pixels ([`GLYPH_MEAN`]).

/// The backdrop variants, each `(name, main-pass shader)`: the position shader of each kind that a
/// backend draws. A kind that gains a main-pass shader needs one here.
pub const BACKDROP_VARIANTS: [(&str, &str); 5] = [
    ("shadow_backdrop", "shadow_position"),
    ("quad_backdrop", "quad_position"),
    ("line_backdrop", "line"),
    ("glyph_backdrop", "glyph_position"),
    ("color_glyph_backdrop", "color_glyph_position"),
];

/// `surface_px` as `common.wgsl` writes it, for the main pass: the position as it is.
const MAIN_SURFACE_PX: &str = "fn surface_px(position: vec2<f32>) -> vec2<f32> {
    return position;
}";

/// `surface_px` for the backdrop: the target's pixel times the scale, from the surface position of
/// the target's corner. Every number is a multiple of a half, so the result is exact: the centre of
/// the first of the four surface pixels the target's pixel covers.
const BACKDROP_SURFACE_PX: &str = "fn surface_px(position: vec2<f32>) -> vec2<f32> {
    return position * pc.surface_scale + pc.surface_origin;
}";

/// The surface pixel over the viewport, which both `to_clip`s (Vulkan's and Metal's) start from.
const MAIN_VIEWPORT_SHARE: &str = "pixel / pc.viewport";

/// The same for the backdrop, whose viewport is its target: the inverse of [`BACKDROP_SURFACE_PX`],
/// over the target's size.
const BACKDROP_VIEWPORT_SHARE: &str =
    "(pixel - pc.surface_origin) / pc.surface_scale / pc.viewport";

/// One change of a main-pass shader's text: `(what, main pass, backdrop)`.
type Change = (&'static str, &'static str, &'static str);

/// What the quad's backdrop variant changes: a side under two surface pixels becomes two, with the
/// colours faded by the share it fills, placed so that the target pixel that holds its middle draws
/// it: the middle less one pixel, and less the half pixel between that target pixel's centre and
/// where it is drawn. A quad of no or negative size stays invisible.
const KEEP_THIN_QUAD: Change = (
    "quad_position.wgsl",
    "quad: QuadInput) -> QuadVarying {",
    "raw: QuadInput) -> QuadVarying {
    let thin = raw.bounds.zw < vec2<f32>(2.0);
    let share = clamp(raw.bounds.zw * 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let middle = raw.bounds.xy + raw.bounds.zw * 0.5;
    var quad = raw;
    quad.bounds = vec4<f32>(
        select(raw.bounds.xy, middle - 1.5, thin),
        select(raw.bounds.zw, vec2<f32>(2.0), thin),
    );
    quad.fill = raw.fill * (share.x * share.y);
    quad.border = raw.border * (share.x * share.y);",
);

/// What the line's backdrop variant changes: a line is measured from the target pixel's centre,
/// half a surface pixel past where it is drawn, so the line moves back by that half; and a line
/// under two surface pixels wide becomes two, faded by the share it fills, as
/// `Scene::line_instances` does for one under a pixel.
const KEEP_THIN_LINE: Change = (
    "line.wgsl",
    "line: LineInput) -> LineVarying {",
    "raw: LineInput) -> LineVarying {
    var line = raw;
    line.points = raw.points - 0.5;
    line.half_width = max(raw.half_width, 1.0);
    line.color = raw.color * min(raw.half_width, 1.0);",
);

/// What a glyph's backdrop variant changes. The mean of the four surface pixels under a target
/// pixel is one read of the linear sampler at the corner between them, half a pixel past the first
/// one's centre: exact for an unscaled glyph.
const GLYPH_MEAN: [Change; 3] = [
    (
        // The linear sampler at every scale.
        "a glyph's vertex stage",
        "select(0u, 1u, any(glyph.bounds.zw != glyph.uv.zw))",
        "1u",
    ),
    (
        // One pixel more on the left and at the top: a target pixel whose first surface pixel lies
        // just before the glyph still covers the glyph's first column or row.
        "a glyph's vertex stage",
        "to_clip(glyph.bounds.xy + corner * glyph.bounds.zw)",
        "to_clip(glyph.bounds.xy - 1.0 + corner * (glyph.bounds.zw + 1.0))",
    ),
    (
        // Held to the glyph's source rectangle, so the filter reads no farther than the empty texel
        // around it in the atlas, however small the glyph is drawn.
        "a glyph's fragment stage",
        "in.uv_rect.xy + (position - in.bounds.xy) / in.bounds.zw * in.uv_rect.zw",
        "in.uv_rect.xy + clamp((position + 0.5 - in.bounds.xy) / in.bounds.zw, vec2<f32>(0.0), \
         vec2<f32>(1.0)) * in.uv_rect.zw",
    ),
];

/// The changes of the main-pass shader `body`, told by the varying it declares.
fn changes_of(body: &str) -> &'static [Change] {
    if body.contains("struct QuadVarying") {
        &[KEEP_THIN_QUAD]
    } else if body.contains("struct LineVarying") {
        &[KEEP_THIN_LINE]
    } else if body.contains("atlas_sampler_linear") {
        &GLYPH_MEAN
    } else {
        &[]
    }
}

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

/// The source of a backdrop variant: `prelude`, the main pass's (`common.wgsl`, or its MSL form
/// with the y flip, and what else the shader includes), with the two maps replaced, then `body`,
/// the main-pass shader, with what it changes to keep what is thinner than a target pixel.
pub fn backdrop_source(prelude: &str, body: &str) -> String {
    let prelude = replace_once(prelude, MAIN_SURFACE_PX, BACKDROP_SURFACE_PX, "common.wgsl");
    let prelude = replace_once(
        &prelude,
        MAIN_VIEWPORT_SHARE,
        BACKDROP_VIEWPORT_SHARE,
        "to_clip",
    );
    let mut variant = body.to_owned();
    for &(what, main_pass, backdrop) in changes_of(body) {
        variant = replace_once(&variant, main_pass, backdrop, what);
    }
    format!("{prelude}\n{variant}")
}
