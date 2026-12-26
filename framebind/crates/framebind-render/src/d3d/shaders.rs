//! The shaders of the Direct3D 11 backend: which shader draws each scene kind, and, on Windows, the
//! bytecode `build.rs` embeds from `shaders/d3d/<name>.vs.cso` and `<name>.ps.cso`.
//!
//! The bytecode is FXC's, compiled from `shaders/d3d/<name>.hlsl` by the `shaders` route of
//! `scripts/build-desktop.sh` on a Windows machine for Shader Model 4.0 (`vs_4_0` and `ps_4_0`), and
//! checked in with the HLSL. The integration test `every_hlsl_source_matches_its_manifest_hash`
//! (`tests/d3d_shaders/`) holds the HLSL to naga's output of the WGSL and every file to
//! `shaders/d3d/manifest.txt`. A shader whose bytecode is not there yet makes the backend refuse to
//! start (`NO_BYTECODE`).

use crate::scene::Kind;

#[path = "../../shaders/hlsl.rs"]
#[expect(
    dead_code,
    reason = "the composition and its bindings serve the integration test that writes the HLSL"
)]
pub(crate) mod hlsl;

/// The shader of each kind the backend draws, in [`hlsl::HLSL_SHADERS`]' order. Glass has none: its
/// fallback quads draw with the quad's.
pub(crate) const KIND_SHADERS: [(Kind, &str); 6] = [
    (Kind::Shadow, hlsl::HLSL_SHADERS[0]),
    (Kind::Quad, hlsl::HLSL_SHADERS[1]),
    (Kind::Picture, hlsl::HLSL_SHADERS[2]),
    (Kind::Line, hlsl::HLSL_SHADERS[3]),
    (Kind::Glyph, hlsl::HLSL_SHADERS[4]),
    (Kind::ColorGlyph, hlsl::HLSL_SHADERS[5]),
];

/// The bytecode of one shader: its vertex stage and its pixel stage.
#[cfg(target_os = "windows")]
pub(crate) struct Bytecode {
    pub(crate) vertex: &'static [u8],
    pub(crate) pixel: &'static [u8],
}

/// One shader's name and its two stages' bytecode, `None` for a stage not compiled into this build.
#[cfg(target_os = "windows")]
type ShaderBytecode = (&'static str, Option<&'static [u8]>, Option<&'static [u8]>);

/// Each shader of [`hlsl::HLSL_SHADERS`] as `(name, vertex, pixel)`, `None` for a stage whose
/// `.cso` is not in `shaders/d3d/` (written by `build.rs`).
#[cfg(target_os = "windows")]
const BYTECODE: [ShaderBytecode; 6] = include!(concat!(env!("OUT_DIR"), "/d3d_bytecode.rs"));

/// The bytecode of shader `name`; `None` when either stage was not compiled into this build.
#[cfg(target_os = "windows")]
pub(crate) fn bytecode(name: &str) -> Option<Bytecode> {
    let (_, vertex, pixel) = BYTECODE.iter().find(|(shader, ..)| *shader == name)?;
    Some(Bytecode {
        vertex: (*vertex)?,
        pixel: (*pixel)?,
    })
}
