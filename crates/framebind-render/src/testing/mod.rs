//! Test support: a [`Scene`]'s instances as plain arrays, and renderers that draw it into an image.

use crate::instances::{
    ColorGlyphInstance, GlassInstance, GlyphInstance, LineInstance, PictureInstance, QuadInstance,
    ShadowInstance,
};
use crate::scene::Scene;

/// A CPU renderer of a [`Scene`], and the comparison of two images.
pub mod reference;

/// A Metal renderer that draws a [`Scene`] off-screen and reads the image back.
#[cfg(target_vendor = "apple")]
pub mod metal;

/// A Direct3D 11 renderer that draws a [`Scene`] off-screen and reads the image back.
#[cfg(target_os = "windows")]
pub mod d3d;

/// The instances of a scene by kind, each in push order. Colours are linear and premultiplied.
pub struct InstanceData {
    /// The shadows.
    pub shadows: Vec<ShadowInstance>,
    /// The glass surfaces.
    pub glass: Vec<GlassInstance>,
    /// The quads.
    pub quads: Vec<QuadInstance>,
    /// The pictures.
    pub pictures: Vec<PictureInstance>,
    /// The lines.
    pub lines: Vec<LineInstance>,
    /// The grey glyphs.
    pub glyphs: Vec<GlyphInstance>,
    /// The colour glyphs.
    pub color_glyphs: Vec<ColorGlyphInstance>,
}

/// Collects every instance of `scene`.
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
