//! The glass primitive, and how it is placed in a layer.
//!
//! A backend with the glass pass draws it as glass. Any other draws its fallback quad
//! ([`glass_fallback_of`](crate::instances::glass_fallback_of)).

use super::{
    Bounds, Clipped, INSTANCE_KINDS, Kind, Scene, Shadow, kind_index, line_box, shadow_extent,
};
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::glass::{ladder_place, read_reach_px, rungs_read};

/// The widest band at a glass surface's edge, in px: the lens's band and curve, the border, the
/// rim's line and glow. Values are limited to `0.0..=MAX_GLASS_BAND_PX`.
pub const MAX_GLASS_BAND_PX: f32 = 256.0;

/// The limit of [`Glass::tone`]: `-MAX_GLASS_TONE..=MAX_GLASS_TONE` for the first three numbers and
/// `0.0..=MAX_GLASS_TONE` for the last.
pub const MAX_GLASS_TONE: f32 = 4.0;

const MAX_RIM_LEVEL: f32 = 255.0;

const MAX_SIDE_POWER: f32 = 16.0;

/// The bend at a glass surface's edge.
///
/// A pixel `d` px in from the edge reads the backdrop `band_px * (1 - d / curve_px)^2` px further
/// in, never past the middle. The edge then shows a mirrored copy of what lies further in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassLens {
    /// How far the read moves at the edge, in px. At most half the shorter side.
    pub band_px: f32,
    /// How far in from the edge the lens bends, in px. 0 draws no lens.
    pub curve_px: f32,
    /// The share of the bend that the blurred read takes, 0.0 to 1.0.
    pub blur_share: f32,
}

/// The light inside a glass surface's edge: a thin line and a wider glow. It is brighter at the top
/// and bottom than at the sides. Levels are in steps of 1/255, added to the toned colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassRim {
    /// The line's level, and what a dark backdrop adds to it.
    pub line: [f32; 2],
    /// The glow's level, and what a dark backdrop adds to it.
    pub glow: [f32; 2],
    /// The depth at which the line falls to 1/e, in px. 0 draws no line.
    pub line_px: f32,
    /// The depth at which the glow falls to 1/e, in px. 0 draws no glow.
    pub glow_px: f32,
    /// How fast the rim fades towards the sides: the power of the normal's vertical part.
    pub side_power: f32,
    /// The share of the rim that the sides keep, 0.0 to 1.0.
    pub floor: f32,
}

/// The largest [`Glass::blur_px`] and [`Glass::sharp_px`]. It lies past the widest blur the pass
/// makes.
pub const MAX_GLASS_BLUR_PX: f32 = 256.0;

/// A glass surface: what was drawn before it, blurred, toned, bent at the edge and lit by a rim.
///
/// Sizes are in physical pixels. The tone and the mix work on sRGB-encoded values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    /// The rectangle.
    pub bounds: Rect,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// The opaque fill drawn where the glass pass does not run.
    pub fallback: Rgba,
    /// How far the border reaches in from the edge. 0 draws none.
    pub border_width: f32,
    /// The border's colour.
    pub border: Rgba,
    /// The sigma of the blurred read, in px.
    pub blur_px: f32,
    /// The sigma of the sharp read, in px. Up to 2 px this is the half-size backdrop itself.
    pub sharp_px: f32,
    /// The tone curve `[q0, q1, q2, s]`. With `Y` the luma of the backdrop colour `C`, the result
    /// is `q0 + q1 Y + q2 Y^2 + s (C - Y)`.
    pub tone: [f32; 4],
    /// How much of the sharp read shows where it is darker than the blur, and where it is lighter.
    /// 0.0 to 1.0 each.
    pub mix: [f32; 2],
    /// The bend at the edge.
    pub lens: GlassLens,
    /// The light inside the edge.
    pub rim: GlassRim,
    /// Draws the fallback always. For a surface over something that must not show through it.
    pub fallback_only: bool,
    /// The opacity of the finished glass, or of its fallback, 0.0 to 1.0.
    pub opacity: f32,
}

impl Glass {
    /// Whether [`Scene::push_glass`] can draw it: finite bounds and radii, no NaN, and an opacity
    /// above 0. A caller uses it to leave out what belongs to the surface, such as a dark shape
    /// under it.
    pub fn is_drawable(&self) -> bool {
        checked(*self).is_some()
    }
}

/// `v` within `0.0..=max`. `v` must not be NaN.
fn within(v: f32, max: f32) -> f32 {
    v.clamp(0.0, max)
}

/// The lens of `g` within its limits. Without a curve there is no band. No value may be NaN.
fn checked_lens(g: &Glass) -> GlassLens {
    let curve_px = within(g.lens.curve_px, MAX_GLASS_BAND_PX);
    let half = g.bounds.w.abs().min(g.bounds.h.abs()) / 2.0;
    let band_px = if curve_px > 0.0 {
        within(g.lens.band_px, MAX_GLASS_BAND_PX).min(half)
    } else {
        0.0
    };
    GlassLens {
        band_px,
        curve_px,
        blur_share: within(g.lens.blur_share, 1.0),
    }
}

/// The rim within its limits. A term without width gets no level, so the shader never divides by 0.
/// No value may be NaN.
fn checked_rim(r: GlassRim) -> GlassRim {
    let term = |levels: [f32; 2], width: f32| {
        let width = within(width, MAX_GLASS_BAND_PX);
        let levels = if width > 0.0 {
            levels.map(|c| within(c, MAX_RIM_LEVEL))
        } else {
            [0.0; 2]
        };
        (levels, width)
    };
    let (line, line_px) = term(r.line, r.line_px);
    let (glow, glow_px) = term(r.glow, r.glow_px);
    GlassRim {
        line,
        glow,
        line_px,
        glow_px,
        side_power: within(r.side_power, MAX_SIDE_POWER),
        floor: within(r.floor, 1.0),
    }
}

/// The numbers of `g` that must not be NaN.
fn model_numbers(g: &Glass) -> [f32; 17] {
    let (l, r) = (g.lens, g.rim);
    [
        g.sharp_px,
        g.tone[0],
        g.tone[1],
        g.tone[2],
        g.tone[3],
        g.mix[0],
        g.mix[1],
        l.band_px,
        l.curve_px,
        l.blur_share,
        r.line[0],
        r.line[1],
        r.glow[0],
        r.glow[1],
        r.line_px,
        r.glow_px,
        r.side_power,
    ]
}

/// `g` with every number within its limit, or `None` when it cannot be drawn.
fn checked(g: Glass) -> Option<Glass> {
    let shape = [g.bounds.x, g.bounds.y, g.bounds.w, g.bounds.h];
    if !shape.iter().chain(&g.radii).all(|v| v.is_finite()) {
        return None;
    }
    let rest = [g.border_width, g.blur_px, g.opacity, g.rim.floor];
    if rest.into_iter().chain(model_numbers(&g)).any(f32::is_nan) || g.opacity <= 0.0 {
        return None;
    }
    let [q0, q1, q2, s] = g.tone;
    let signed = |q: f32| q.clamp(-MAX_GLASS_TONE, MAX_GLASS_TONE);
    Some(Glass {
        border_width: within(g.border_width, MAX_GLASS_BAND_PX),
        blur_px: within(g.blur_px, MAX_GLASS_BLUR_PX),
        sharp_px: within(g.sharp_px, MAX_GLASS_BLUR_PX),
        tone: [
            signed(q0),
            signed(q1),
            signed(q2),
            within(s, MAX_GLASS_TONE),
        ],
        mix: g.mix.map(|a| within(a, 1.0)),
        lens: checked_lens(&g),
        rim: checked_rim(g.rim),
        opacity: within(g.opacity, 1.0),
        ..g
    })
}

/// The sigmas of a surface's two reads of its backdrop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlassReads {
    pub(crate) sharp_px: f32,
    pub(crate) blur_px: f32,
}

impl GlassReads {
    /// Where the two lie on the blur ladder ([`ladder_place`]).
    pub(crate) fn places(self) -> [f32; 2] {
        [self.sharp_px, self.blur_px].map(ladder_place)
    }

    /// The rungs of the ladder they use, as bits.
    pub(crate) fn rungs(self) -> u8 {
        let [sharp, blur] = self.places();
        rungs_read(sharp) | rungs_read(blur)
    }
}

/// The reads of `g`. When the mix shows only one of them, the other takes the same sigma, so no
/// blur is made for nothing.
pub(crate) fn glass_reads(g: &Glass) -> GlassReads {
    let all = |share: f32| g.mix.iter().all(|&a| a == share);
    GlassReads {
        sharp_px: if all(0.0) { g.blur_px } else { g.sharp_px },
        blur_px: if all(1.0) { g.sharp_px } else { g.blur_px },
    }
}

/// How far from the place it reads a pixel of `g` can pick up colour, in px.
pub(crate) fn glass_read_px(g: &Glass) -> f32 {
    let reads = glass_reads(g);
    read_reach_px(reads.sharp_px).max(read_reach_px(reads.blur_px))
}

/// How far the lens of `g` can move a read, in px, after the limits.
pub(crate) fn glass_lens_band_px(g: &Glass) -> f32 {
    checked_lens(g).band_px
}

/// The pixels the glass draws.
pub(crate) fn glass_visible(c: &Clipped<Glass>) -> Bounds {
    Bounds::covered(c.item.bounds).intersect(Bounds::of(c.clip))
}

/// Where anything drawn before can show in the visible part of `c`.
///
/// The lens moves a read inwards by at most its band, so the reads stay inside the bounds. The blur
/// then widens them by [`glass_read_px`]. Content under the clipped-away part of the surface can
/// count. A surface that draws its fallback reads nothing.
pub(crate) fn glass_reach(c: &Clipped<Glass>) -> Bounds {
    let visible = glass_visible(c);
    if c.item.fallback_only {
        return visible;
    }
    let read = visible.grown(glass_lens_band_px(&c.item));
    let read = read.intersect(Bounds::covered(c.item.bounds));
    read.grown(glass_read_px(&c.item))
}

/// The visible part of `extent`.
fn drawn_extent<T>(c: &Clipped<T>, extent: Rect) -> Bounds {
    Bounds::covered(extent).intersect(Bounds::of(c.clip))
}

impl Scene {
    /// Adds a glass surface under the current clip.
    ///
    /// It draws after the shadows of its layer and before everything else in it, so it starts a new
    /// layer unless the current one holds only shadows and glass. Its own shadows, pushed just
    /// before it, move to the new layer. There they draw under the glass and stay out of its
    /// backdrop. A shadow that something else covers stays where it is.
    ///
    /// The surface counts in its layer with its reach ([`Scene::glass_reach`]), not its bounds.
    ///
    /// Drops one with a non-finite bound or radius, a NaN, an opacity of 0 or less, or nothing
    /// inside the clip. Other numbers are limited: see [`MAX_GLASS_BLUR_PX`], [`MAX_GLASS_BAND_PX`]
    /// and [`MAX_GLASS_TONE`]. Rim levels go up to 255, the side power up to 16, and shares and
    /// opacity up to 1.
    ///
    /// The [`Glass::fallback`] and the border are drawn instead when the crate is built without the
    /// `glass` feature, when the device cannot run the pass or is too slow for it, and when the
    /// surface exceeds a limit of the pass.
    pub fn push_glass(&mut self, g: Glass) {
        if let Some(c) = self.clipped_glass(g) {
            self.place_glass(&c);
            self.glass.push(c);
        }
    }

    /// The rectangle whose content could show through `g` if it were pushed now, in px. `None` when
    /// [`Scene::push_glass`] would drop `g`. Ignores [`Glass::fallback_only`], so a caller can use
    /// it to decide that flag.
    pub fn glass_reach(&self, g: &Glass) -> Option<Rect> {
        let c = self.clipped_glass(Glass {
            fallback_only: false,
            ..*g
        })?;
        let reach = glass_reach(&c);
        Some(Rect {
            x: reach.x0,
            y: reach.y0,
            w: reach.x1 - reach.x0,
            h: reach.y1 - reach.y0,
        })
    }

    /// `g` within its limits, under the current clip and darken. `None` when nothing would be
    /// drawn.
    fn clipped_glass(&self, g: Glass) -> Option<Clipped<Glass>> {
        let c = Clipped {
            item: checked(g)?,
            clip: self.clip(),
            darken: self.darken,
        };
        (!glass_visible(&c).is_empty()).then_some(c)
    }

    /// [`Scene::place`] for a glass surface, which records its reach.
    fn place_glass(&mut self, c: &Clipped<Glass>) {
        let k = kind_index(Kind::Glass);
        if self.drawn[k + 1..].iter().any(|later| !later.is_empty()) {
            self.new_layer_from(self.own_shadows(self.shadow_run.max(1)));
        }
        self.shadow_run = 0;
        self.drawn[k] = self.drawn[k].union(glass_reach(c));
        self.painted = self.painted.union(glass_visible(c));
    }

    /// Starts a new layer that takes the last `shadows` shadows of the current one with it.
    pub(super) fn new_layer_from(&mut self, shadows: u32) {
        self.new_layer();
        if let Some(starts) = self.layers.last_mut() {
            starts[kind_index(Kind::Shadow)] -= shadows;
        }
    }

    /// How many of the current layer's last shadows a new layer can take, at most `most`. It stops
    /// at the first that something of the layer covers, because moving that one would change
    /// pixels.
    pub(super) fn own_shadows(&self, most: usize) -> u32 {
        let s = kind_index(Kind::Shadow);
        let start = self.layers.last().map_or(0, |starts| starts[s]) as usize;
        let uncovered = |c: &&Clipped<Shadow>| {
            let extent = drawn_extent(c, shadow_extent(&c.item));
            !self.drawn[s + 1..]
                .iter()
                .any(|later| later.overlaps(extent))
        };
        let own = self.shadows[start..]
            .iter()
            .rev()
            .take(most)
            .take_while(uncovered);
        // At most the length of a list, which is a `u32`.
        own.count() as u32
    }

    /// Where each kind's list starts in the layer that holds glass `i`.
    fn layer_starts_of_glass(&self, i: usize) -> [u32; INSTANCE_KINDS] {
        let k = kind_index(Kind::Glass);
        let i = u32::try_from(i).unwrap_or(u32::MAX);
        self.layers
            .iter()
            .rev()
            .find(|starts| starts[k] <= i)
            .copied()
            .unwrap_or([0; INSTANCE_KINDS])
    }

    /// How many instances in the layers before glass `i` meet `reach`. Earlier glass counts as its
    /// fallback, and every picture counts, even when its slot has no texture.
    pub(crate) fn glass_backdrop_instances(&self, i: usize, reach: Bounds) -> usize {
        let ends = self.layer_starts_of_glass(i);
        let end = |kind: Kind| ends[kind_index(kind)] as usize;
        let meets = |b: Bounds| b.overlaps(reach);
        let shadows = self.shadows[..end(Kind::Shadow)]
            .iter()
            .filter(|c| meets(drawn_extent(c, shadow_extent(&c.item))));
        let glass = self.glass[..end(Kind::Glass)]
            .iter()
            .filter(|c| meets(drawn_extent(c, c.item.bounds)));
        let quads = self.quads[..end(Kind::Quad)]
            .iter()
            .filter(|c| meets(drawn_extent(c, c.item.bounds)));
        let pictures = self.pictures[..end(Kind::Picture)]
            .iter()
            .filter(|c| meets(drawn_extent(c, c.item.bounds)));
        let lines = self.lines[..end(Kind::Line)]
            .iter()
            .filter(|c| meets(drawn_extent(c, line_box(&c.item))));
        let glyphs = self.glyphs[..end(Kind::Glyph)]
            .iter()
            .filter(|c| meets(drawn_extent(c, c.item.bounds)));
        let color_glyphs = self.color_glyphs[..end(Kind::ColorGlyph)]
            .iter()
            .filter(|c| meets(drawn_extent(c, c.item.bounds)));
        shadows.count()
            + glass.count()
            + quads.count()
            + pictures.count()
            + lines.count()
            + glyphs.count()
            + color_glyphs.count()
    }
}
