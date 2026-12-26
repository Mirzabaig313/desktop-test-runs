//! Reading a [`Scene`] for tests: [`instances`] collects every instance array, so a test that
//! asserts on a colour or a position reads one `Vec` per primitive kind. The renderer streams
//! instances with the iterators of [`Scene`] instead, and nothing outside tests calls this
//! (rule 93 of `AGENTS.md`, [D-API-18](../../../docs/decisions.md#d-api-18)).

use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, PictureInstance, QuadInstance,
    ShadowInstance,
};
use crate::scene::Scene;

/// A CPU renderer of a [`Scene`] for tests and tools: it draws a scene into an RGBA8 image, and
/// compares two images.
pub mod reference;

/// The Metal renderer for tests and tools (Apple targets): draws a [`Scene`] off-screen and reads
/// the image back.
#[cfg(target_vendor = "apple")]
pub mod metal;

/// The Direct3D 11 renderer for tests and tools (Windows): draws a [`Scene`] off-screen on the GPU's
/// adapter or on WARP and reads the image back.
#[cfg(target_os = "windows")]
pub mod d3d;

/// GPU-ready instance arrays; colors are linear premultiplied.
pub struct InstanceData {
    /// The shadows, in push order.
    pub shadows: Vec<ShadowInstance>,
    /// The glass surfaces, in push order.
    pub glass: Vec<GlassInstance>,
    /// The quads, in push order.
    pub quads: Vec<QuadInstance>,
    /// The pictures, in push order.
    pub pictures: Vec<PictureInstance>,
    /// The lines, in push order.
    pub lines: Vec<LineInstance>,
    /// The grey glyphs, in push order.
    pub glyphs: Vec<GlyphInstance>,
    /// The colour glyphs, in push order.
    pub color_glyphs: Vec<ColorGlyphInstance>,
}

/// Every instance array of `scene`, collected. It allocates one `Vec` per kind.
pub fn instances(scene: &Scene) -> InstanceData {
    InstanceData {
        shadows: scene.shadow_instances().collect(),
        glass: scene.glass_instances().collect(),
        quads: scene.quad_instances().collect(),
        pictures: scene.picture_instances().collect(),
        lines: scene.line_instances().collect(),
        glyphs: scene.glyph_instances().collect(),
        color_glyphs: scene.color_glyph_instances().collect(),
    }
}
