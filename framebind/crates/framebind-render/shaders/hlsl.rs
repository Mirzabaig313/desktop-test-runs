//! How the Direct3D 11 shaders' WGSL source is composed for naga's HLSL writer, and the shaders the
//! backend draws with. Included by `build.rs` (`#[path]`, which embeds each shader's bytecode for a
//! Windows target), by the Direct3D backend (`src/d3d/shaders.rs`) and by the integration test that
//! writes and checks `shaders/d3d/*.hlsl` (`tests/d3d_shaders/`), so the build, the backend and the
//! test read one table. It names no naga type: WGSL has no includes, so composing is text.
//!
//! The composition starts from the source the MSL step composes (`msl.rs`'s prelude, whose
//! `to_clip` writes the y-up clip space Direct3D shares with Metal) and changes two things naga
//! would otherwise write for Direct3D 12 only:
//!
//! - the push block: naga writes `var<immediate>` as `ConstantBuffer<T>`, a Shader Model 5.1 type;
//!   a `var<uniform>` is a `cbuffer`, which Shader Model 4 has;
//! - the samplers: naga writes every sampler as a read from Direct3D 12's sampler heap, so each
//!   `textureSampleLevel` of these shaders becomes a read of `texel_fetch.wgsl`, which needs no
//!   sampler, and the sampler bindings go.

/// The shaders the backend draws with, without extension, in the order of the scene kinds they draw:
/// shadow, quad (glass surfaces too, as their fallback quads), picture (colour form U), line, glyph
/// and colour glyph. Each is the position variant (`line.wgsl` has none) that Metal draws with.
pub const HLSL_SHADERS: [&str; 6] = [
    "shadow_position",
    "quad_position",
    "picture_position",
    "line",
    "glyph_position",
    "color_glyph_position",
];

/// The folder, under the crate, of the written HLSL, its bytecode and the manifest of their hashes.
pub const HLSL_FOLDER: &str = "shaders/d3d";

/// The push block's declaration as `common.wgsl` writes it. The composition replaces this text, so
/// it must match the file exactly.
pub const IMMEDIATE_PUSH: &str = "var<immediate> pc: PushConstants;";

/// The `@group(0)` binding of the push block as a uniform buffer: register `b0`.
pub const PUSH_BINDING: u32 = 15;

/// The push block as a uniform buffer at [`PUSH_BINDING`].
pub const UNIFORM_PUSH: &str = "@group(0) @binding(15) var<uniform> pc: PushConstants;";

/// The `@group(0)` binding of the texture a shader reads (the atlas, or a picture's slot texture):
/// register `t0`.
pub const TEXTURE_BINDING: u32 = 0;

/// The glyph shaders' samplers, and their reads of the atlas, each with the text that takes its
/// place: the declarations go, the reads become `texel_fetch.wgsl`'s. Each must occur once in a
/// shader that holds the first.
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

/// The picture shader's samplers and reads (`picture_shade.wgsl`), as [`ATLAS_EDITS`].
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

/// `source`, a shader composed as the MSL step composes it, with the push block as a uniform buffer
/// and each sampler read in [`ATLAS_EDITS`] and [`PICTURE_EDITS`] made a texel fetch, with `fetch`
/// (`texel_fetch.wgsl`) added when it reads a texture.
///
/// # Panics
/// When `source` does not hold [`IMMEDIATE_PUSH`] exactly once, when it holds the first text of an
/// edit list but not each of the list's texts exactly once, or when a sampler or a
/// `textureSample` call is left after the edits: an edit to a shader's sampling would otherwise
/// write HLSL that no Direct3D 11 compiler takes, with no word on why.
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
