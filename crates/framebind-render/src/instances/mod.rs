use std::fmt;
use std::mem::offset_of;

use bytemuck::{Pod, Zeroable};

use crate::color::{Rgba, to_linear_premul};
use crate::scene::{
    Clipped, Glass, INSTANCE_KINDS, Kind, Picture, Quad, Scene, darken_factor, glass_lens_band_px,
    glass_reads, line_alpha_scale, line_half_width,
};

// Every instance carries `clip` (x, y, w, h in physical pixels); the
// fragment shaders discard what falls outside it. Field order is the
// shader's `@location` order (see `vulkan/pipelines/mod.rs`), except in the
// colour glyph's depth variant: its paint-order number, at byte 52, is
// location 5, after the darken factor at byte 56, location 4.

/// A [`Quad`] as the GPU reads it; colours linear premultiplied, their red, green and blue
/// multiplied by the scene's darken ([`Scene::set_darken`]) when it was pushed.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct QuadInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// Corner radii: top-left, top-right, bottom-right, bottom-left, in pixels.
    pub radii: [f32; 4],
    /// The fill colour, darkened.
    pub fill: [f32; 4],
    /// The border colour, darkened.
    pub border: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// The border's width in pixels.
    pub border_width: f32,
    /// The paint-order number the opaque path's depth test reads; 0 when it is off (see
    /// `pack::opaque`). No vertex attribute reads it.
    pub(crate) sequence: u32,
    _pad: [f32; 2],
}

/// A [`Shadow`](crate::scene::Shadow) as the GPU reads it; colour linear premultiplied and
/// darkened by the scene's darken.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct ShadowInstance {
    /// The unblurred rectangle: x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// The colour, darkened.
    pub color: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// The corner radius in pixels.
    pub radius: f32,
    /// The Gaussian's sigma in pixels.
    pub blur: f32,
    /// The paint-order number, as in [`QuadInstance`].
    pub(crate) sequence: u32,
    _pad: f32,
}

/// A grey [`Glyph`](crate::scene::Glyph) as the GPU reads it; colour linear premultiplied and
/// darkened by the scene's darken. `Debug` prints neither `bounds` nor `uv`: a glyph's size and
/// its place in the atlas can tell which letter was drawn.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy)]
pub struct GlyphInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// The source rectangle in atlas pixels: x, y, w, h.
    pub uv: [f32; 4],
    /// The tint, darkened.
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

/// A line: the segment from `points.xy` to `points.zw`, drawn as a capsule of radius
/// `half_width` (see `shaders/line.wgsl`).
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct LineInstance {
    /// The two ends: x0, y0, x1, y1 in physical pixels.
    pub points: [f32; 4],
    /// The colour, darkened, then scaled for a line thinner than a pixel.
    pub color: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// Half the drawn width, in pixels (at least 0.5).
    pub half_width: f32,
    /// The paint-order number, as in [`QuadInstance`].
    pub(crate) sequence: u32,
    _pad: [f32; 2],
}

/// A color glyph: its colors come from the color atlas, scaled by `opacity`, and their red,
/// green and blue by `color_factor`, the darken factor the scene gives it. `Debug` prints neither
/// `bounds` nor `uv`, as [`GlyphInstance`]'s.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy)]
pub struct ColorGlyphInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// The source rectangle in colour-atlas pixels: x, y, w, h.
    pub uv: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// 0.0 to 1.0.
    pub opacity: f32,
    /// The paint-order number, as in [`QuadInstance`].
    pub(crate) sequence: u32,
    /// `1 - darken` of the scene's darken, in steps of 1/255: what the shaders multiply the
    /// atlas colour's red, green and blue by, 1.0 when nothing is darkened. It follows the
    /// paint-order number, at byte 56.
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

/// A [`Picture`] as the GPU reads it: 80 bytes. Its texels come from its
/// slot, scaled by `opacity`, and their red, green and blue by `color_factor`, the darken factor
/// the scene gives it. No shader reads `generation`: partial redraw hashes it with the rest of
/// the instance, so a new upload of the slot changes the picture's hash.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct PictureInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// The source rectangle in the slot's texels: x, y, w, h.
    pub uv: [f32; 4],
    /// Corner radii: top-left, top-right, bottom-right, bottom-left, in pixels.
    pub radii: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// 0.0 to 1.0.
    pub opacity: f32,
    /// The paint-order number, as in [`QuadInstance`].
    pub(crate) sequence: u32,
    /// `1 - darken` of the scene's darken, in steps of 1/255, as in [`ColorGlyphInstance`].
    pub(crate) color_factor: f32,
    /// The slot's upload count when the picture was pushed, in the last word.
    pub(crate) generation: u32,
}

/// A [`Glass`] surface as the GPU reads it: 208 bytes. Colours linear premultiplied and
/// darkened, as every instance's. The shader reads the fields up to `blurred_bend`; no shader reads
/// `fallback`, `sequence` or `flags`. `flags` holds the fallback bit, so it is the field whose change
/// makes the bytes differ when the surface turns to its fallback; `sequence` is the paint-order
/// number, as in [`QuadInstance`].
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub struct GlassInstance {
    /// x, y, w, h in physical pixels.
    pub bounds: [f32; 4],
    /// Corner radii: top-left, top-right, bottom-right, bottom-left, in pixels.
    pub radii: [f32; 4],
    /// The border colour, darkened.
    pub border: [f32; 4],
    /// The clip: x, y, w, h in physical pixels.
    pub clip: [f32; 4],
    /// The tone curve: q0, q1, q2 and s ([`Glass::tone`]).
    pub tone: [f32; 4],
    /// The lens's band B and curve L, then the rim's line and glow widths, in pixels.
    pub lens_rim: [f32; 4],
    /// The rim's four levels: c_line, c_glow, c_line_dark, c_glow_dark, in steps of 1/255.
    pub rim_c: [f32; 4],
    /// The rim's side power and floor, then the sharp read's a_dark and a_light.
    pub rim_mix: [f32; 4],
    /// Where the surface's blurred backdrop sits in the backdrop target: x, y, w, h in its
    /// texels. The glass plan writes it (`GlassPlan::place`); all 0 in a surface it did not place.
    pub(crate) backdrop: [f32; 4],
    /// The border's width in pixels.
    pub border_width: f32,
    /// `1 - darken` of the scene's darken, as in [`ColorGlyphInstance`]: what the shader multiplies
    /// the tone's lift q0 and the rim by. The backdrop needs none: it is drawn from darkened
    /// instances.
    pub(crate) color_factor: f32,
    /// The half-size texel of the surface that sits at `backdrop`'s corner: x in the low 16 bits, y
    /// in the high 16 ([`pack_origin`]).
    pub(crate) backdrop_origin: u32,
    /// What the shader multiplies the finished colour and its coverage by, 0.0 to 1.0. The colours
    /// above do not hold it.
    pub opacity: f32,
    /// Where the sharp read lies on the blur ladder: a rung, or between two (`glass/levels.rs`).
    pub(crate) sharp_read: f32,
    /// Where the blurred read lies on the blur ladder.
    pub(crate) blurred_read: f32,
    /// What part of the lens's bend the blurred read takes, 0.0 to 1.0 ([`GlassLens::blur_share`]).
    ///
    /// [`GlassLens::blur_share`]: crate::scene::GlassLens::blur_share
    pub(crate) blurred_bend: f32,
    /// The fallback fill, darkened. No shader reads it: a surface drawn as its fallback is a quad.
    pub fallback: [f32; 4],
    /// The paint-order number, as in [`QuadInstance`].
    pub(crate) sequence: u32,
    /// Bit 0: the surface draws its fallback fill only.
    pub(crate) flags: u32,
    _pad: [f32; 3],
}

/// [`GlassInstance::backdrop_origin`] of a half-size texel: its x in the low 16 bits, its y in the
/// high 16. Both fit: a surface's sides are at most 16,384 px, 8,192 at half size.
#[cfg_attr(
    not(any(test, feature = "glass")),
    expect(dead_code, reason = "only the glass plan places a surface")
)]
pub(crate) fn pack_origin([x, y]: [u32; 2]) -> u32 {
    debug_assert!(x <= 0xFFFF && y <= 0xFFFF, "a half-size texel fits 16 bits");
    (x & 0xFFFF) | (y << 16)
}

/// The [`GlassInstance::flags`] bit of a surface that draws its fallback fill only.
const GLASS_FALLBACK_ONLY: u32 = 1;

/// A glass surface as the GPU instance it is drawn from, with no paint-order number and no
/// place in the backdrop target.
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

/// The quad a glass surface is drawn as where the pass does not run: its fallback fill and its
/// border, faded by its opacity, over its bounds and radii, under its clip and darken. A quad draws
/// its fill and its border on parts of a pixel that do not overlap, so fading each fades the whole.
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

/// [`glass_fallback_quad`] as the GPU reads it: byte for byte the instance of that quad pushed in
/// the surface's place. The packer writes it into the ring's glass array, which is drawn with the quad
/// pipeline: in the main pass for a surface not drawn as glass, and in a later surface's backdrop.
pub(crate) fn glass_fallback_of(c: &Clipped<Glass>) -> QuadInstance {
    quad_instance_of(&glass_fallback_quad(c))
}

/// The flat interior of an opaque quad as the opaque pipeline reads it: whole pixels, one
/// colour, and the paint-order number of the quad it came from.
#[repr(C)]
#[derive(Pod, Zeroable, Clone, Copy, Debug)]
pub(crate) struct OpaqueInstance {
    /// x, y, w, h in whole pixels; the surface fits 16 bits.
    pub(crate) rect: [u16; 4],
    /// The fill, linear premultiplied, as the quad's.
    pub(crate) fill: [f32; 4],
    /// The paint-order number of the quad.
    pub(crate) sequence: u32,
    _pad: u32,
}

impl OpaqueInstance {
    /// The instance of `rect` filled with `fill`, numbered `sequence`.
    pub(crate) const fn new(rect: [u16; 4], fill: [f32; 4], sequence: u32) -> Self {
        Self {
            rect,
            fill,
            sequence,
            _pad: 0,
        }
    }
}

/// Where the paint-order number sits in a [`GlassInstance`], in bytes.
pub(crate) const PLACED_GLASS_SEQUENCE: usize = offset_of!(GlassInstance, sequence);

/// Where the paint-order number sits in the instance the ring holds for `kind`, in bytes; `None`
/// for a glyph, which has no spare bytes and takes its batch's number from the push constants.
/// The ring's glass array holds each surface's fallback quad ([`glass_fallback_of`]); a surface drawn
/// as glass has its number in the placed array too, at [`PLACED_GLASS_SEQUENCE`].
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

/// `color` as the instance holds it: linear premultiplied, its red, green and blue multiplied by
/// the primitive's darken factor (`1 - darken`, exactly 1.0 at darken 0) and its alpha as it is.
/// Every instance's colour goes through here, so the scene's darken has one place to apply.
fn instance_color(color: Rgba, darken: u8) -> [f32; 4] {
    let [r, g, b, a] = to_linear_premul(color);
    let k = darken_factor(darken);
    [r * k, g * k, b * k, a]
}

/// A quad as the GPU instance it is drawn from, with no paint-order number.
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

/// A picture as the GPU instance it is drawn from, with no paint-order number.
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
    /// How many instances of each array the scene holds, in ring order: shadows, glass, quads,
    /// pictures, lines, glyphs, color glyphs. Index it with [`Kind::index`].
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

    /// How many instances of each array the scene has room for without allocating, in the
    /// order of [`Scene::instance_counts`]: a cleared scene keeps it.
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

    // The iterators below convert one primitive at a time, so the renderer can write each
    // instance straight into GPU memory without building the arrays first.

    /// The scene's shadows as GPU instances, in push order; colours linear premultiplied.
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

    /// The scene's glass surfaces as GPU instances, in push order; colours linear
    /// premultiplied.
    pub fn glass_instances(&self) -> impl ExactSizeIterator<Item = GlassInstance> + '_ {
        self.glass.iter().map(glass_instance_of)
    }

    /// The scene's quads as GPU instances, in push order; colours linear premultiplied.
    pub fn quad_instances(&self) -> impl ExactSizeIterator<Item = QuadInstance> + '_ {
        self.quads.iter().map(quad_instance_of)
    }

    /// The scene's pictures as GPU instances, in push order.
    pub fn picture_instances(&self) -> impl ExactSizeIterator<Item = PictureInstance> + '_ {
        self.pictures.iter().map(picture_instance_of)
    }

    /// The scene's lines as GPU instances, in push order; colours linear premultiplied. A
    /// line thinner than a pixel comes out 1 px wide with its colour scaled by its width, so it
    /// does not shimmer as it moves across pixel centres.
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

    /// The scene's grey glyphs as GPU instances, in push order; colours linear premultiplied.
    pub fn glyph_instances(&self) -> impl ExactSizeIterator<Item = GlyphInstance> + '_ {
        self.glyphs.iter().map(|c| GlyphInstance {
            bounds: c.item.bounds.to_array(),
            uv: c.item.uv.to_array(),
            color: instance_color(c.item.color, c.darken),
            clip: c.clip.to_array(),
        })
    }

    /// The scene's color glyphs as GPU instances, in push order.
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
