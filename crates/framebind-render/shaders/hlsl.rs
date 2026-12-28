//! Composes the WGSL for naga's HLSL writer. Included by `build.rs`, by the Direct3D backend
//! (`src/d3d/shaders.rs`) and by `tests/d3d_shaders/`, which writes and checks
//! `shaders/d3d/*.hlsl`.
//!
//! The source is the one the MSL step composes, since Direct3D's clip space is y-up as Metal's is.
//! Two things are changed that naga would write for Direct3D 12 only:
//!
//! - the push block becomes a uniform buffer, since `ConstantBuffer<T>` needs Shader Model 5.1;
//! - each `textureSampleLevel` becomes a texel fetch, since naga reads every sampler from Direct3D
//!   12's sampler heap.

/// The shaders the backend draws with. First the position set, in the order of the scene kinds:
/// shadow, quad (also for the fallback of a glass surface), picture, line, glyph and colour glyph.
/// Then the clamped set in the same order, whose line has no clip test (stage 1). Then the flat
/// shader of opaque interiors, and pass B's depth variants with the line that keeps its clip test
/// last (stage 2).
pub const HLSL_SHADERS: [&str; 20] = [
    "shadow_position",
    "quad_position",
    "picture_position",
    "line",
    "glyph_position",
    "color_glyph_position",
    "shadow_clamped",
    "quad_clamped",
    "picture_clamped",
    "line_clamped",
    "glyph_clamped",
    "color_glyph_clamped",
    "opaque",
    "shadow_depth",
    "quad_depth",
    "picture_depth",
    "line_clamped_depth",
    "glyph_depth",
    "color_glyph_depth",
    "line_depth",
];

/// The folder of the HLSL, its bytecode and the manifest of their hashes.
pub const HLSL_FOLDER: &str = "shaders/d3d";

/// The push block as `common.wgsl` declares it.
pub const IMMEDIATE_PUSH: &str = "var<immediate> pc: PushConstants;";

/// The push block's binding: register `b0`.
pub const PUSH_BINDING: u32 = 15;

/// The push block as a uniform buffer.
pub const UNIFORM_PUSH: &str = "@group(0) @binding(15) var<uniform> pc: PushConstants;";

/// The binding of the atlas or picture texture: register `t0`.
pub const TEXTURE_BINDING: u32 = 0;

/// The glyph shaders' samplers and texture reads, each with its replacement.
pub const ATLAS_EDITS: [(&str, &str); 4] = [
    ("@group(0) @binding(1) var atlas_sampler: sampler;", ""),
    (
        "@group(0) @binding(2) var atlas_sampler_linear: sampler;",
        "",
    ),
    (
        "textureSampleLevel(atlas, atlas_sampler_linear, uv, 0.0)",
        "fetch_linear(atlas, uv)",
    ),
    (
        "textureSampleLevel(atlas, atlas_sampler, uv, 0.0)",
        "fetch_nearest(atlas, uv)",
    ),
];

/// The same for `picture_shade.wgsl`.
pub const PICTURE_EDITS: [(&str, &str); 4] = [
    ("@group(0) @binding(1) var picture_sampler: sampler;", ""),
    (
        "@group(0) @binding(2) var picture_sampler_linear: sampler;",
        "",
    ),
    (
        "textureSampleLevel(picture_texture, picture_sampler_linear, at, 0.0)",
        "fetch_linear(picture_texture, at)",
    ),
    (
        "textureSampleLevel(picture_texture, picture_sampler, at, 0.0)",
        "fetch_nearest(picture_texture, at)",
    ),
];

/// `source`, composed as for MSL, in the form Direct3D 11 takes. `fetch` is `texel_fetch.wgsl`.
///
/// # Panics
/// When a text to replace is missing or there twice, or when a sampler is left.
pub fn direct3d_source(source: &str, fetch: &str) -> String {
    assert_eq!(
        source.matches(IMMEDIATE_PUSH).count(),
        1,
        "common.wgsl must declare the push block exactly once, as `{IMMEDIATE_PUSH}`"
    );
    let mut source = source.replacen(IMMEDIATE_PUSH, UNIFORM_PUSH, 1);
    let mut reads_texture = false;
    for edits in [&ATLAS_EDITS, &PICTURE_EDITS] {
        if !source.contains(edits[0].0) {
            continue;
        }
        for (from, to) in edits {
            assert_eq!(
                source.matches(from).count(),
                1,
                "a shader that declares `{}` must hold `{from}` exactly once",
                edits[0].0
            );
            source = source.replacen(from, to, 1);
        }
        reads_texture = true;
    }
    assert!(
        !source.contains("textureSample") && !source.contains(": sampler"),
        "a sampler is left that naga writes for Direct3D 12 only: give it an edit in shaders/hlsl.rs"
    );
    if reads_texture {
        source = format!("{source}\n{fetch}");
    }
    source
}
