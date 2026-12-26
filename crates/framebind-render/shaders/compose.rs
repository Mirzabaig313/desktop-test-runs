//! Which shaders include `rounded_rect.wgsl`, and how a depth variant's WGSL source is composed
//! from its base shader. Included by `build.rs` (`#[path]`, which compiles the words) and by
//! `tests/shader_layout.rs`, so the build and the layout test read the same source. WGSL has no
//! includes, so composing is text.
//!
//! It also composes the picture shaders in both colour forms ([`picture_source`]).

/// The shaders that include `rounded_rect.wgsl` (the rounded rectangle's distance field), after
/// `common.wgsl`. naga writes an unused function into a shader's words, so no other shader
/// includes it.
/// The picture shaders take it too, through [`picture_source`].
pub const WITH_ROUNDED_RECT: [&str; 4] = ["quad", "quad_position", "quad_clamped", "glass"];

/// Pass B's seven depth-writing variants (stage 2), each `(name, base shader)`. A variant is its
/// base with the base's `vs_main` made the plain function `vs_base`, and a wrapper `vs_main`
/// (`<name>.wgsl`) that runs it and writes the depth of the instance's paint-order number
/// (`depth.wgsl`), so no maths is copied. Each variant's fragment stage is its base's.
pub const DEPTH_VARIANTS: [(&str, &str); 7] = [
    ("quad_depth", "quad_clamped"),
    ("shadow_depth", "shadow_clamped"),
    ("glyph_depth", "glyph_clamped"),
    ("color_glyph_depth", "color_glyph_clamped"),
    ("line_clamped_depth", "line_clamped"),
    ("line_depth", "line"),
    // The glass surface, which only a build with the `glass` feature embeds.
    ("glass_depth", "glass"),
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

/// One picture shader: its name (the SPIR-V and MSL file names), the file it is built from, and
/// whether it is pass B's depth variant of that file and whether it draws form S.
pub struct PictureVariant {
    /// The shader's name: `<base>` in form U, `<base>_srgb` in form S, with `picture_depth` for
    /// the depth variant.
    pub name: &'static str,
    /// The file the vertex and fragment stages come from, without extension.
    pub base: &'static str,
    /// Pass B's depth variant: the base's vertex stage run by `picture_depth.wgsl`, as
    /// [`DEPTH_VARIANTS`] are composed.
    pub depth: bool,
    /// Form S, which samples an `_SRGB` texture: composed without `picture_decode.wgsl`.
    pub srgb: bool,
}

/// The picture shaders: the four variants of each glyph-like kind (interpolated, position,
/// clamped, and the clamped one with a depth), in form U and then in form S. Form S is composed
/// from the same files: no file is copied for it.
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

/// The text of the files a picture shader is composed from: `common.wgsl` (or its MSL prelude),
/// `clamp.wgsl`, `rounded_rect.wgsl`, `picture_decode.wgsl`, `picture_shade.wgsl`, `depth.wgsl`,
/// the variant's base file and `picture_depth.wgsl`.
pub struct PictureFiles<'a> {
    /// `common.wgsl`, or for the MSL its prelude with Metal's `to_clip`.
    pub common: &'a str,
    /// `clamp.wgsl`, which only a clamped base takes.
    pub clamp: &'a str,
    /// `rounded_rect.wgsl`: a picture's corners cover as a quad's do.
    pub rounded_rect: &'a str,
    /// `picture_decode.wgsl`, form U's decode.
    pub decode: &'a str,
    /// `picture_shade.wgsl`, the fragment maths every picture shader shares.
    pub shade: &'a str,
    /// `depth.wgsl`, which only a depth variant takes.
    pub depth: &'a str,
    /// The variant's base file.
    pub base: &'a str,
    /// `picture_depth.wgsl`, the depth variants' wrapper.
    pub wrapper: &'a str,
}

/// How form U's `picture_shade` turns the sample into colour. Form S's texture decodes before
/// the filter, so form S takes the sample as it is.
const FORM_U_COLOUR: &str = "let c = picture_decode(sample);";

/// The same line in form S.
const FORM_S_COLOUR: &str = "let c = sample;";

/// The source of picture shader `variant`: `common`, `clamp` when the base is the clamped file,
/// `rounded_rect`, in form U `decode`, then `shade` (in form S with the decode taken out), then
/// the base, run by the wrapper for a depth variant. A `shade` that does not hold
/// [`FORM_U_COLOUR`] exactly once is a mistake in the build and panics: form S would otherwise
/// keep the decode, or fail to parse without a word on why.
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
