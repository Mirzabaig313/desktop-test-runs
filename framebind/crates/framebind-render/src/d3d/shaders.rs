//! Which shader draws each scene kind and, on Windows, its bytecode.
//!
//! The `shaders` route of `scripts/build-desktop.sh` compiles `shaders/d3d/<name>.hlsl` with FXC on
//! Windows (`vs_4_0` and `ps_4_0`), and the result is checked in. `tests/d3d_shaders/` holds the
//! HLSL to naga's output and every file to `manifest.txt`. The backend refuses to start when a
//! shader's bytecode is missing.

use crate::scene::Kind;

#[path = "../../shaders/hlsl.rs"]
#[expect(
    dead_code,
    reason = "the composition and its bindings serve the integration test that writes the HLSL"
)]
pub(crate) mod hlsl;

/// Glass has none, as its fallback quads use the quad's.
pub(crate) const KIND_SHADERS: [(Kind, &str); 6] = [
    (Kind::Shadow, hlsl::HLSL_SHADERS[0]),
    (Kind::Quad, hlsl::HLSL_SHADERS[1]),
    (Kind::Picture, hlsl::HLSL_SHADERS[2]),
    (Kind::Line, hlsl::HLSL_SHADERS[3]),
    (Kind::Glyph, hlsl::HLSL_SHADERS[4]),
    (Kind::ColorGlyph, hlsl::HLSL_SHADERS[5]),
];

#[cfg(target_os = "windows")]
pub(crate) struct Bytecode {
    pub(crate) vertex: &'static [u8],
    pub(crate) pixel: &'static [u8],
}

/// A shader's name, its vertex and its pixel stage. `None` for a stage not compiled into this
/// build.
#[cfg(target_os = "windows")]
type ShaderBytecode = (&'static str, Option<&'static [u8]>, Option<&'static [u8]>);

/// Written by `build.rs`.
#[cfg(target_os = "windows")]
const BYTECODE: [ShaderBytecode; 6] = include!(concat!(env!("OUT_DIR"), "/d3d_bytecode.rs"));

/// `None` when either stage was not compiled into this build.
#[cfg(target_os = "windows")]
pub(crate) fn bytecode(name: &str) -> Option<Bytecode> {
    let (_, vertex, pixel) = BYTECODE.iter().find(|(shader, ..)| *shader == name)?;
    Some(Bytecode {
        vertex: (*vertex)?,
        pixel: (*pixel)?,
    })
}
