//! Composes the WGSL of the depth variants and the picture shaders, since WGSL has no includes.
//! Included by `build.rs` and by `tests/shader_layout.rs`.

/// The shaders that include `rounded_rect.wgsl` after `common.wgsl`. naga keeps unused functions,
/// so no other shader includes it. The picture shaders get it through [`picture_source`].
pub const WITH_ROUNDED_RECT: [&str; 4] = ["quad", "quad_position", "quad_clamped", "glass"];

/// The shaders that need `clamp.wgsl` after `common.wgsl`. Only these, since naga writes unused
/// functions into the output. The depth variants of a clamped base get it through their base.
pub const WITH_CLAMP: [&str; 4] = [
    "shadow_clamped",
    "quad_clamped",
    "glyph_clamped",
    "color_glyph_clamped",
];

/// The depth-writing variants, each `(name, base shader)`. A variant wraps the base's vertex stage
/// and writes the depth of the instance's paint-order number. The fragment stage is the base's.
pub const DEPTH_VARIANTS: [(&str, &str); 7] = [
    ("quad_depth", "quad_clamped"),
    ("shadow_depth", "shadow_clamped"),
    ("glyph_depth", "glyph_clamped"),
    ("color_glyph_depth", "color_glyph_clamped"),
    ("line_clamped_depth", "line_clamped"),
    ("line_depth", "line"),
    // Embedded only with the `glass` feature.
    ("glass_depth", "glass"),
];

/// How every base starts its vertex stage.
const VERTEX_ENTRY: &str = "@vertex\nfn vs_main(@builtin(vertex_index) vertex_index: u32, ";

/// WGSL cannot call an entry point, so the base's `vs_main` becomes the plain function `vs_base`,
/// which `wrapper` calls. Panics when the base does not start its vertex stage with
/// [`VERTEX_ENTRY`].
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

/// One picture shader. Form U decodes sRGB in the shader, form S samples an `_SRGB` texture.
pub struct PictureVariant {
    /// The name of the SPIR-V and MSL files.
    pub name: &'static str,
    /// The file with the vertex and fragment stages, without extension.
    pub base: &'static str,
    /// Whether it writes depth, as [`DEPTH_VARIANTS`] do.
    pub depth: bool,
    /// Whether it is form S.
    pub srgb: bool,
}

/// Every picture shader, in form U and then in form S.
pub const PICTURE_VARIANTS: [PictureVariant; 8] = [
    picture_variant("picture", "picture", false, false),
    picture_variant("picture_position", "picture_position", false, false),
    picture_variant("picture_clamped", "picture_clamped", false, false),
    picture_variant("picture_depth", "picture_clamped", true, false),
    picture_variant("picture_srgb", "picture", false, true),
    picture_variant("picture_position_srgb", "picture_position", false, true),
    picture_variant("picture_clamped_srgb", "picture_clamped", false, true),
    picture_variant("picture_depth_srgb", "picture_clamped", true, true),
];

const fn picture_variant(
    name: &'static str,
    base: &'static str,
    depth: bool,
    srgb: bool,
) -> PictureVariant {
    PictureVariant {
        name,
        base,
        depth,
        srgb,
    }
}

/// The files a picture shader is composed from.
pub struct PictureFiles<'a> {
    /// `common.wgsl`, or its MSL prelude.
    pub common: &'a str,
    /// `clamp.wgsl`, for a clamped base.
    pub clamp: &'a str,
    /// `rounded_rect.wgsl`.
    pub rounded_rect: &'a str,
    /// `picture_decode.wgsl`, for form U.
    pub decode: &'a str,
    /// `picture_shade.wgsl`.
    pub shade: &'a str,
    /// `depth.wgsl`, for a depth variant.
    pub depth: &'a str,
    /// The variant's base file.
    pub base: &'a str,
    /// `picture_depth.wgsl`, for a depth variant.
    pub wrapper: &'a str,
}

/// The line of `picture_shade.wgsl` that form S replaces, since its texture decodes before the
/// filter.
const FORM_U_COLOUR: &str = "let c = picture_decode(sample);";

const FORM_S_COLOUR: &str = "let c = sample;";

/// The source of picture shader `variant`. Panics when `files.shade` does not hold
/// [`FORM_U_COLOUR`] exactly once.
pub fn picture_source(variant: &PictureVariant, files: &PictureFiles) -> String {
    let clamp = if variant.base == "picture_clamped" {
        files.clamp
    } else {
        ""
    };
    let shade = if variant.srgb {
        assert_eq!(
            files.shade.matches(FORM_U_COLOUR).count(),
            1,
            "{}: picture_shade.wgsl must hold `{FORM_U_COLOUR}` exactly once",
            variant.name
        );
        files.shade.replacen(FORM_U_COLOUR, FORM_S_COLOUR, 1)
    } else {
        format!("{}\n{}", files.decode, files.shade)
    };
    let prelude = format!("{}\n{clamp}\n{}\n{shade}", files.common, files.rounded_rect);
    if variant.depth {
        depth_variant_source(
            variant.name,
            &prelude,
            files.depth,
            files.base,
            files.wrapper,
        )
    } else {
        format!("{prelude}\n{}", files.base)
    }
}
