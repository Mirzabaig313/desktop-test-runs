use std::fmt;
use std::mem::offset_of;

use bytemuck::{Pod, Zeroable};

use crate::color::{Rgba, to_linear_premul};
use crate::scene::{
    Clipped, Glass, INSTANCE_KINDS, Kind, Picture, Quad, Scene, darken_factor, glass_lens_band_px,
    glass_reads, line_alpha_scale, line_half_width,
};

// `clip` is x, y, w, h in physical pixels, and the fragment shaders discard what lies outside. The
// fields are in the order of the shader's `@location`s. A paint-order number comes after them.

/// A [`Quad`] as the GPU reads it. Colours are linear, premultiplied and darkened.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct QuadInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// Corner radii in pixels: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// The fill colour.
    pub fill: [f32; 4],
    /// The border colour.
    pub border: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// The border's width in pixels.
    pub border_width: f32,
    /// The paint-order number for the opaque path's depth test, or 0 (see `pack::opaque`).
    pub(crate) sequence: u32,
    _pad: [f32; 2],
}

/// A [`Shadow`](crate::scene::Shadow) as the GPU reads it. The colour is linear, premultiplied and
/// darkened.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct ShadowInstance {
    /// The rectangle before the blur: x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// The colour.
    pub color: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// The corner radius in pixels.
    pub radius: f32,
    /// The Gaussian's sigma in pixels.
    pub blur: f32,
    /// See [`QuadInstance::sequence`].
    pub(crate) sequence: u32,
    _pad: f32,
}

/// A grey [`Glyph`](crate::scene::Glyph) as the GPU reads it. The colour is linear, premultiplied
/// and darkened.
///
/// `Debug` prints neither `bounds` nor `uv`, which can tell the letter that was drawn.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy)]
pub struct GlyphInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// The source rectangle in atlas texels: x, y, w, h.
    pub uv: [f32; 4],
    /// The tint.
    pub color: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
}

impl fmt::Debug for GlyphInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlyphInstance")
            .field("color", &self.color)
            .field("clip", &self.clip)
            .finish_non_exhaustive()
    }
}

/// A [`Line`](crate::scene::Line) as the GPU reads it: a segment drawn as a capsule of radius
/// `half_width`.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct LineInstance {
    /// The two ends: x0, y0, x1, y1 in physical pixels.
    pub points: [f32; 4],
    /// The colour, faded for a line thinner than a pixel.
    pub color: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// Half the drawn width in pixels, at least 0.5.
    pub half_width: f32,
    /// See [`QuadInstance::sequence`].
    pub(crate) sequence: u32,
    _pad: [f32; 2],
}

/// A [`ColorGlyph`](crate::scene::ColorGlyph) as the GPU reads it.
///
/// `Debug` prints neither `bounds` nor `uv`, which can tell the emoji that was drawn.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy)]
pub struct ColorGlyphInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// The source rectangle in atlas texels: x, y, w, h.
    pub uv: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// 0.0 to 1.0.
    pub opacity: f32,
    /// See [`QuadInstance::sequence`].
    pub(crate) sequence: u32,
    /// The factor for the texel's red, green and blue: 1 less the scene's darken.
    pub(crate) color_factor: f32,
    _pad: f32,
}

impl fmt::Debug for ColorGlyphInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ColorGlyphInstance")
            .field("clip", &self.clip)
            .field("opacity", &self.opacity)
            .field("color_factor", &self.color_factor)
            .finish_non_exhaustive()
    }
}

/// A [`Picture`] as the GPU reads it.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct PictureInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// The source rectangle in the slot's texels: x, y, w, h.
    pub uv: [f32; 4],
    /// Corner radii in pixels: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// 0.0 to 1.0.
    pub opacity: f32,
    /// See [`QuadInstance::sequence`].
    pub(crate) sequence: u32,
    /// See [`ColorGlyphInstance::color_factor`].
    pub(crate) color_factor: f32,
    /// How often the slot was filled. No shader reads it, but partial redraw hashes it.
    pub(crate) generation: u32,
}

/// A [`Glass`] surface as the GPU reads it. Colours are linear, premultiplied and darkened. The
/// shader reads the fields up to `blurred_bend`.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct GlassInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// Corner radii in pixels: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// The border colour.
    pub border: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// The tone curve ([`Glass::tone`]).
    pub tone: [f32; 4],
    /// The lens's band and curve, then the widths of the rim's line and glow, in pixels.
    pub lens_rim: [f32; 4],
    /// The rim's levels, in steps of 1/255: line, glow, then what a dark backdrop adds to each.
    pub rim_c: [f32; 4],
    /// The rim's side power and floor, then [`Glass::mix`].
    pub rim_mix: [f32; 4],
    /// The surface's region in the backdrop target: x, y, w, h in texels. Written by
    /// `GlassPlan::place`, and 0 for a surface that has none.
    pub(crate) backdrop: [f32; 4],
    /// The border's width in pixels.
    pub border_width: f32,
    /// 1 less the scene's darken. For the tone's lift and the rim. The backdrop is already
    /// darkened.
    pub(crate) color_factor: f32,
    /// The half-size texel of the surface at the corner of `backdrop` (see [`pack_origin`]).
    pub(crate) backdrop_origin: u32,
    /// The opacity of the finished glass, 0.0 to 1.0. The colours above do not include it.
    pub opacity: f32,
    /// The sharp read's place on the blur ladder (`glass/levels.rs`).
    pub(crate) sharp_read: f32,
    /// The blurred read's place on the blur ladder.
    pub(crate) blurred_read: f32,
    /// The share of the lens's bend that the blurred read takes, 0.0 to 1.0.
    pub(crate) blurred_bend: f32,
    /// The fallback colour. No shader reads it, since a fallback is drawn as a quad.
    pub fallback: [f32; 4],
    /// See [`QuadInstance::sequence`].
    pub(crate) sequence: u32,
    /// Bit 0 is [`GLASS_FALLBACK_ONLY`]. No shader reads it, but partial redraw hashes it.
    pub(crate) flags: u32,
    _pad: [f32; 3],
}

/// Packs a half-size texel: x in the low 16 bits, y in the high 16. A surface has at most 8,192 of
/// them per side.
#[cfg_attr(
    not(any(test, feature = "glass")),
    expect(dead_code, reason = "only the glass plan places a surface")
)]
pub(crate) fn pack_origin([x, y]: [u32; 2]) -> u32 {
    debug_assert!(x <= 0xFFFF && y <= 0xFFFF, "a half-size texel fits 16 bits");
    (x & 0xFFFF) | (y << 16)
}

/// The surface draws its fallback only.
const GLASS_FALLBACK_ONLY: u32 = 1;

/// Has no paint-order number and no place in the backdrop target yet.
pub(crate) fn glass_instance_of(c: &Clipped<Glass>) -> GlassInstance {
    let (g, rim) = (&c.item, c.item.rim);
    let [sharp_read, blurred_read] = glass_reads(g).places();
    GlassInstance {
        bounds: g.bounds.to_array(),
        radii: g.radii,
        border: instance_color(g.border, c.darken),
        clip: c.clip.to_array(),
        tone: g.tone,
        lens_rim: [
            glass_lens_band_px(g),
            g.lens.curve_px,
            rim.line_px,
            rim.glow_px,
        ],
        rim_c: [rim.line[0], rim.glow[0], rim.line[1], rim.glow[1]],
        rim_mix: [rim.side_power, rim.floor, g.mix[0], g.mix[1]],
        backdrop: [0.0; 4],
        border_width: g.border_width,
        color_factor: darken_factor(c.darken),
        backdrop_origin: 0,
        opacity: g.opacity,
        sharp_read,
        blurred_read,
        blurred_bend: g.lens.blur_share,
        fallback: instance_color(g.fallback, c.darken),
        sequence: 0,
        flags: if g.fallback_only {
            GLASS_FALLBACK_ONLY
        } else {
            0
        },
        _pad: [0.0; 3],
    }
}

/// The quad drawn where the glass pass does not run. The fill and the border of a quad do not
/// overlap, so fading each fades the whole.
pub(crate) fn glass_fallback_quad(c: &Clipped<Glass>) -> Clipped<Quad> {
    let g = &c.item;
    let faded = |Rgba(r, g, b, a): Rgba, by: f32| Rgba(r, g, b, (f32::from(a) * by).round() as u8);
    Clipped {
        item: Quad {
            bounds: g.bounds,
            radii: g.radii,
            fill: faded(g.fallback, g.opacity),
            border_width: g.border_width,
            border: faded(g.border, g.opacity),
        },
        clip: c.clip,
        darken: c.darken,
    }
}

/// The instance of [`glass_fallback_quad`].
pub(crate) fn glass_fallback_of(c: &Clipped<Glass>) -> QuadInstance {
    quad_instance_of(&glass_fallback_quad(c))
}

/// The flat interior of an opaque quad.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub(crate) struct OpaqueInstance {
    /// x, y, w, h in physical pixels.
    pub(crate) rect: [u16; 4],
    /// The quad's fill, linear premultiplied.
    pub(crate) fill: [f32; 4],
    /// The quad's paint-order number.
    pub(crate) sequence: u32,
    _pad: u32,
}

impl OpaqueInstance {
    pub(crate) const fn new(rect: [u16; 4], fill: [f32; 4], sequence: u32) -> Self {
        Self {
            rect,
            fill,
            sequence,
            _pad: 0,
        }
    }
}

/// The offset of the paint-order number in a [`GlassInstance`].
pub(crate) const PLACED_GLASS_SEQUENCE: usize = offset_of!(GlassInstance, sequence);

/// The offset of the paint-order number in the ring's instance for `kind`. `None` for a glyph,
/// which has no room and gets it from the push constants. For glass this is the fallback quad's.
pub(crate) fn sequence_offset(kind: Kind) -> Option<usize> {
    match kind {
        Kind::Shadow => Some(offset_of!(ShadowInstance, sequence)),
        Kind::Glass | Kind::Quad => Some(offset_of!(QuadInstance, sequence)),
        Kind::Picture => Some(offset_of!(PictureInstance, sequence)),
        Kind::Line => Some(offset_of!(LineInstance, sequence)),
        Kind::ColorGlyph => Some(offset_of!(ColorGlyphInstance, sequence)),
        Kind::Glyph => None,
    }
}

/// The colour of an instance: linear, premultiplied and darkened. The alpha is not darkened.
fn instance_color(color: Rgba, darken: u8) -> [f32; 4] {
    let [r, g, b, a] = to_linear_premul(color);
    let k = darken_factor(darken);
    [r * k, g * k, b * k, a]
}

/// Has no paint-order number yet.
pub(crate) fn quad_instance_of(c: &Clipped<Quad>) -> QuadInstance {
    QuadInstance {
        bounds: c.item.bounds.to_array(),
        radii: c.item.radii,
        fill: instance_color(c.item.fill, c.darken),
        border: instance_color(c.item.border, c.darken),
        clip: c.clip.to_array(),
        border_width: c.item.border_width,
        sequence: 0,
        _pad: [0.0; 2],
    }
}

/// Has no paint-order number yet.
pub(crate) fn picture_instance_of(c: &Clipped<Picture>) -> PictureInstance {
    PictureInstance {
        bounds: c.item.bounds.to_array(),
        uv: c.item.uv.to_array(),
        radii: c.item.radii,
        clip: c.clip.to_array(),
        opacity: f32::from(c.item.opacity) / 255.0,
        sequence: 0,
        color_factor: darken_factor(c.darken),
        generation: c.item.generation,
    }
}

impl Scene {
    /// The number of instances of each kind. Index it with [`Kind::index`].
    pub fn instance_counts(&self) -> [usize; INSTANCE_KINDS] {
        [
            self.shadows.len(),
            self.glass.len(),
            self.quads.len(),
            self.pictures.len(),
            self.lines.len(),
            self.glyphs.len(),
            self.color_glyphs.len(),
        ]
    }

    /// The number of instances of each kind the scene has room for. Index it with [`Kind::index`].
    /// [`Scene::clear`] keeps the room.
    pub fn instance_capacities(&self) -> [usize; INSTANCE_KINDS] {
        [
            self.shadows.capacity(),
            self.glass.capacity(),
            self.quads.capacity(),
            self.pictures.capacity(),
            self.lines.capacity(),
            self.glyphs.capacity(),
            self.color_glyphs.capacity(),
        ]
    }

    // The iterators below convert one primitive at a time, so an instance can go straight into GPU
    // memory.

    /// The shadows as GPU instances, in push order.
    pub fn shadow_instances(&self) -> impl ExactSizeIterator<Item = ShadowInstance> + '_ {
        self.shadows.iter().map(|c| ShadowInstance {
            bounds: c.item.bounds.to_array(),
            color: instance_color(c.item.color, c.darken),
            clip: c.clip.to_array(),
            radius: c.item.radius,
            blur: c.item.blur,
            sequence: 0,
            _pad: 0.0,
        })
    }

    /// The glass surfaces as GPU instances, in push order.
    pub fn glass_instances(&self) -> impl ExactSizeIterator<Item = GlassInstance> + '_ {
        self.glass.iter().map(glass_instance_of)
    }

    /// The quads as GPU instances, in push order.
    pub fn quad_instances(&self) -> impl ExactSizeIterator<Item = QuadInstance> + '_ {
        self.quads.iter().map(quad_instance_of)
    }

    /// The pictures as GPU instances, in push order.
    pub fn picture_instances(&self) -> impl ExactSizeIterator<Item = PictureInstance> + '_ {
        self.pictures.iter().map(picture_instance_of)
    }

    /// The lines as GPU instances, in push order. A line thinner than a pixel comes out 1 px wide
    /// and fainter.
    pub fn line_instances(&self) -> impl ExactSizeIterator<Item = LineInstance> + '_ {
        self.lines.iter().map(|c| {
            let scale = line_alpha_scale(c.item.width);
            LineInstance {
                points: [c.item.from[0], c.item.from[1], c.item.to[0], c.item.to[1]],
                color: instance_color(c.item.color, c.darken).map(|v| v * scale),
                clip: c.clip.to_array(),
                half_width: line_half_width(c.item.width),
                sequence: 0,
                _pad: [0.0; 2],
            }
        })
    }

    /// The grey glyphs as GPU instances, in push order.
    pub fn glyph_instances(&self) -> impl ExactSizeIterator<Item = GlyphInstance> + '_ {
        self.glyphs.iter().map(|c| GlyphInstance {
            bounds: c.item.bounds.to_array(),
            uv: c.item.uv.to_array(),
            color: instance_color(c.item.color, c.darken),
            clip: c.clip.to_array(),
        })
    }

    /// The colour glyphs as GPU instances, in push order.
    pub fn color_glyph_instances(&self) -> impl ExactSizeIterator<Item = ColorGlyphInstance> + '_ {
        self.color_glyphs.iter().map(|c| ColorGlyphInstance {
            bounds: c.item.bounds.to_array(),
            uv: c.item.uv.to_array(),
            clip: c.clip.to_array(),
            opacity: f32::from(c.item.opacity) / 255.0,
            sequence: 0,
            color_factor: darken_factor(c.darken),
            _pad: 0.0,
        })
    }
}

#[cfg(test)]
mod tests;
