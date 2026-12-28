//! What an element keeps of its [`Visual`].

use framebind_render::color::Rgba;

use super::{GlassStyle, ShadowStyle, Visual};

/// A [`Visual`] without its [`GlassStyle`]. Few elements have glass, and it is larger than the rest
/// together, so an element keeps it in a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlainVisual {
    pub background: Option<Rgba>,
    pub radii: [f32; 4],
    pub border: Option<(f32, Rgba)>,
    pub shadow: Option<ShadowStyle>,
    pub opacity: f32,
    pub darken: f32,
    pub clip: bool,
    pub focus_ring: Option<Rgba>,
    pub focus_ring_width: f32,
    pub focus_ring_offset: f32,
    pub focus_ring_gap: Option<Rgba>,
}

impl Visual {
    /// Destructures the visual, so that a new field cannot be forgotten here.
    pub(crate) fn split(self) -> (PlainVisual, Option<GlassStyle>) {
        let Visual {
            background,
            radii,
            border,
            shadow,
            glass,
            opacity,
            darken,
            clip,
            focus_ring,
            focus_ring_width,
            focus_ring_offset,
            focus_ring_gap,
        } = self;
        let plain = PlainVisual {
            background,
            radii,
            border,
            shadow,
            opacity,
            darken,
            clip,
            focus_ring,
            focus_ring_width,
            focus_ring_offset,
            focus_ring_gap,
        };
        (plain, glass)
    }
}
