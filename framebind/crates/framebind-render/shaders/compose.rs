//! Which shaders include `rounded_rect.wgsl`, and how a depth variant's WGSL source is composed
//! from its base shader. Included by `build.rs` (`#[path]`, which compiles the words) and by
//! `tests/shader_layout.rs`, so the build and the layout test read the same source. WGSL has no
//! includes, so composing is text.

/// The shaders that include `rounded_rect.wgsl` (the rounded rectangle's distance field), after
/// `common.wgsl`. naga writes an unused function into a shader's words, so no other shader
/// includes it.
pub const WITH_ROUNDED_RECT: [&str; 4] = ["quad", "quad_position", "quad_clamped", "glass"];

/// Pass B's six depth-writing variants (stage 2), each `(name, base shader)`. A variant is its
/// base with the base's `vs_main` made the plain function `vs_base`, and a wrapper `vs_main`
/// (`<name>.wgsl`) that runs it and writes the depth of the instance's paint-order number
/// (`depth.wgsl`), so no maths is copied. Each variant's fragment stage is its base's.
pub const DEPTH_VARIANTS: [(&str, &str); 6] = [
    ("quad_depth", "quad_clamped"),
    ("shadow_depth", "shadow_clamped"),
    ("glyph_depth", "glyph_clamped"),
    ("color_glyph_depth", "color_glyph_clamped"),
    ("line_clamped_depth", "line_clamped"),
    ("line_depth", "line"),
];

/// How every base starts its vertex stage: the entry point, and the built-in argument that only
/// an entry point may have.
const VERTEX_ENTRY: &str = "@vertex\nfn vs_main(@builtin(vertex_index) vertex_index: u32, ";

/// The source of depth variant `variant`: `prelude` (`common.wgsl`, and `clamp.wgsl` when the
/// base has it), `depth` (`depth.wgsl`), the base, then the wrapper. WGSL cannot call an entry
/// point, so the base's vertex stage becomes the plain function `vs_base`, which takes the
/// vertex index as an ordinary argument. A base that does not start its vertex stage with the
/// text above is a mistake in the build and panics.
pub fn depth_variant_source(
    variant: &str,
    prelude: &str,
    depth: &str,
    base: &str,
    wrapper: &str,
) -> String {
    assert!(
        base.contains(VERTEX_ENTRY),
        "{variant}: the base shader's vertex stage does not start with `{VERTEX_ENTRY}`"
    );
    let base = base.replacen(VERTEX_ENTRY, "fn vs_base(vertex_index: u32, ", 1);
    format!("{prelude}\n{depth}\n{base}\n{wrapper}")
}
