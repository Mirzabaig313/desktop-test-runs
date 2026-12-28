//! Which shader draws each pipeline of the draw plan and, on Windows, its bytecode.
//!
//! The `shaders` route of `scripts/build-desktop.sh` compiles `shaders/d3d/<name>.hlsl` with FXC on
//! Windows (`vs_4_0` and `ps_4_0`), and the result is checked in. `tests/d3d_shaders/` holds the
//! HLSL to naga's output and every file to `manifest.txt`. The backend refuses to start when a
//! shader it needs has no bytecode.

use crate::draw_plan::PipelineRef;
use crate::lines::LineRoute;
use crate::pipelines::{PipelineSet, RenderPassUse};
use crate::scene::Kind;

#[path = "../../shaders/hlsl.rs"]
#[expect(
    dead_code,
    reason = "the composition and its bindings serve the integration test that writes the HLSL"
)]
pub(crate) mod hlsl;

use self::hlsl::HLSL_SHADERS;

/// The number of shaders, each with a slot in the backend's pipeline table.
#[cfg(target_os = "windows")]
pub(crate) const SHADER_COUNT: usize = HLSL_SHADERS.len();

/// How a pipeline blends and uses depth. The twin of the Vulkan backend's pipeline groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrawState {
    /// Premultiplied over, without depth: every pipeline of a frame drawn without depth.
    Blended,
    /// Blending off, without depth: the interiors of a frame drawn in runs.
    Flat,
    /// Blending off, the test LESS with depth write: pass A's interiors.
    FlatDepthWrite,
    /// Premultiplied over, the test LESS without write: everything else in pass B.
    BlendedDepthTest,
}

/// Which pipelines a backend makes, after the stages its config chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShaderGroup {
    /// The position set, always made.
    Position,
    /// The clamped set (stage 1).
    Clamped,
    /// The flat shader and pass B (stage 2).
    Opaque,
}

/// The group of shader `index` of [`HLSL_SHADERS`]: the order the list documents.
pub(crate) fn group_of(index: usize) -> ShaderGroup {
    match index {
        0..6 => ShaderGroup::Position,
        6..12 => ShaderGroup::Clamped,
        _ => ShaderGroup::Opaque,
    }
}

/// The slot of `name` in [`HLSL_SHADERS`].
pub(crate) fn slot_of(name: &str) -> Option<usize> {
    HLSL_SHADERS.iter().position(|shader| *shader == name)
}

/// The shader that draws `pipeline`, and its state. `None` for a pipeline this backend has not:
/// glass, which draws its fallback quads with the quad's, and the interpolated set.
pub(crate) fn shader_of(pipeline: PipelineRef) -> Option<(&'static str, DrawState)> {
    use DrawState::{Blended, BlendedDepthTest, Flat, FlatDepthWrite};
    let shader = match pipeline {
        PipelineRef::Kind(PipelineSet::Position, kind) => (position_shader(kind)?, Blended),
        PipelineRef::Kind(PipelineSet::Clamped, kind) => (clamped_shader(kind)?, Blended),
        PipelineRef::Kind(PipelineSet::Interpolated, _)
        | PipelineRef::Glass { .. }
        | PipelineRef::GlassPassB { .. } => return None,
        PipelineRef::Line(route, RenderPassUse::ColourOnly) => (
            match route {
                LineRoute::WithClipTest => "line",
                LineRoute::WithoutClipTest => "line_clamped",
            },
            Blended,
        ),
        PipelineRef::Line(route, RenderPassUse::ColourDepth) => (
            match route {
                LineRoute::WithClipTest => "line_depth",
                LineRoute::WithoutClipTest => "line_clamped_depth",
            },
            BlendedDepthTest,
        ),
        PipelineRef::PassB(kind) => (pass_b_shader(kind)?, BlendedDepthTest),
        PipelineRef::Opaque(RenderPassUse::ColourOnly) => ("opaque", Flat),
        PipelineRef::Opaque(RenderPassUse::ColourDepth) => ("opaque", FlatDepthWrite),
    };
    Some(shader)
}

fn position_shader(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::Shadow => "shadow_position",
        Kind::Quad => "quad_position",
        Kind::Picture => "picture_position",
        Kind::Line => "line",
        Kind::Glyph => "glyph_position",
        Kind::ColorGlyph => "color_glyph_position",
        Kind::Glass => return None,
    })
}

/// The plan draws the lines of the clamped set by their route. A line given as a kind keeps its
/// clip test, which is right for any line.
fn clamped_shader(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::Shadow => "shadow_clamped",
        Kind::Quad => "quad_clamped",
        Kind::Picture => "picture_clamped",
        Kind::Line => "line",
        Kind::Glyph => "glyph_clamped",
        Kind::ColorGlyph => "color_glyph_clamped",
        Kind::Glass => return None,
    })
}

/// As [`clamped_shader`], for pass B.
fn pass_b_shader(kind: Kind) -> Option<&'static str> {
    Some(match kind {
        Kind::Shadow => "shadow_depth",
        Kind::Quad => "quad_depth",
        Kind::Picture => "picture_depth",
        Kind::Line => "line_depth",
        Kind::Glyph => "glyph_depth",
        Kind::ColorGlyph => "color_glyph_depth",
        Kind::Glass => return None,
    })
}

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
const BYTECODE: [ShaderBytecode; SHADER_COUNT] =
    include!(concat!(env!("OUT_DIR"), "/d3d_bytecode.rs"));

/// `None` when either stage was not compiled into this build.
#[cfg(target_os = "windows")]
pub(crate) fn bytecode(name: &str) -> Option<Bytecode> {
    let (_, vertex, pixel) = BYTECODE.iter().find(|(shader, ..)| *shader == name)?;
    Some(Bytecode {
        vertex: (*vertex)?,
        pixel: (*pixel)?,
    })
}
