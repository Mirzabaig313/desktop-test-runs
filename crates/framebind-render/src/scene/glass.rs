//! The glass primitive: a rounded rectangle that shows what was drawn before it, blurred, mixed
//! with a sharper read and toned, with a lens band and a rim of light at its edge; and the rule
//! that places it in a layer by its reach.
//!
//! The scene stores the surface. A backend that runs the glass pass (Metal and Vulkan, with the crate's
//! `glass` feature) draws it as glass; every other one draws its fallback quad
//! ([`glass_fallback_of`](crate::instances::glass_fallback_of)) in its place.

use super::{Bounds, Clipped, INSTANCE_KINDS, Kind, Scene, Shadow, kind_index, line_half_width};
use super::{LINE_FEATHER_PAD, shadow_extent};
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::glass::{ladder_place, read_reach_px, rungs_read};

/// The widest band at a glass surface's edge, in px: the lens's band and curve ([`GlassLens`]),
/// the border ([`Glass::border_width`]), the rim's line and glow ([`GlassRim`]). A wider one is
/// this, a negative one 0. The lens's band is held to
/// half the shorter side as well.
pub const MAX_GLASS_BAND_PX: f32 = 256.0;

/// The largest magnitude of a glass surface's tone numbers ([`Glass::tone`]): q0, q1 and q2 lie
/// within `-MAX_GLASS_TONE..=MAX_GLASS_TONE`, s within `0..=MAX_GLASS_TONE`.
pub const MAX_GLASS_TONE: f32 = 4.0;

/// The highest level of a rim term ([`GlassRim::line`], [`GlassRim::glow`]), in steps of 1/255.
const MAX_RIM_LEVEL: f32 = 255.0;

/// The highest power of the rim's fall-off toward the sides ([`GlassRim::side_power`]).
const MAX_SIDE_POWER: f32 = 16.0;

/// A glass surface's lens: the sample is read `band_px * (1 - d / curve_px)^2` px further in along
/// the inward normal, `d` px in from the edge, so the rim shows a mirrored copy of what lies
/// further in. Never past the middle: the shader holds the bend to half the shorter side less `d`.
/// It moves the sharp read, and the blurred read by a share of that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassLens {
    /// B: how far in the sample moves at the edge, px. At most half the shorter side.
    pub band_px: f32,
    /// L: how far in from the edge the lens bends, px. 0 draws no lens, and its band is then 0.
    pub curve_px: f32,
    /// What part of the bend the blurred read takes, 0.0 to 1.0: 0 reads a wide blur straight.
    pub blur_share: f32,
}

/// A glass surface's rim: a thin line and a wider glow inside the edge, brighter at the top and
/// the bottom than at the sides, and brighter over a dark backdrop. Its levels are in steps of
/// 1/255 added to the toned colour; its widths in px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassRim {
    /// The line's level, then what a dark backdrop adds to it: c_line, c_line_dark.
    pub line: [f32; 2],
    /// The glow's level, then what a dark backdrop adds to it: c_glow, c_glow_dark.
    pub glow: [f32; 2],
    /// How far in the line falls to 1/e, px. 0 draws no line.
    pub line_px: f32,
    /// How far in the glow falls to 1/e, px. 0 draws no glow.
    pub glow_px: f32,
    /// How fast the rim fades toward the sides: the power of the normal's vertical part.
    pub side_power: f32,
    /// What part of the rim the sides keep, 0.0 to 1.0.
    pub floor: f32,
}

/// The largest sigma a glass surface asks for, in px, of its blurred read ([`Glass::blur_px`]) and of
/// its sharp one ([`Glass::sharp_px`]): a larger one is this, a negative one 0. It lies past the widest
/// blur the pass makes, so every sigma at or above that one draws the widest.
pub const MAX_GLASS_BLUR_PX: f32 = 256.0;

/// A glass surface, the model fitted to Apple's glass: what was drawn before it under `bounds`,
/// read through its `lens`, blurred by `blur_px`, mixed with the sharp read by `mix`, toned by the
/// curve `tone` on its luma, with the `rim` of light and the border on top. The model works on
/// sRGB-encoded values. Everything is in physical pixels; colours are straight sRGB, as [`Rgba`]
/// always is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    /// The rectangle.
    pub bounds: Rect,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// The opaque fill drawn in place of the glass where the pass does not run.
    pub fallback: Rgba,
    /// How far the border reaches in from the edge; 0 draws none.
    pub border_width: f32,
    /// The border's colour.
    pub border: Rgba,
    /// The sigma of the blurred read, px: a mix of the two blurs of the pass's ladder around it.
    pub blur_px: f32,
    /// The sigma of the sharp read, px, read from the same ladder. Up to 2 px it is the half-size
    /// backdrop itself.
    pub sharp_px: f32,
    /// The tone curve on the mixed backdrop's luma Y: q0, q1, q2 and s, so that the colour is
    /// `q0 + q1 Y + q2 Y^2 + s (C - Y)`.
    pub tone: [f32; 4],
    /// How much of the sharp read darker than the blur shows, then of the sharp read lighter
    /// than it: a_dark, a_light, 0.0 to 1.0.
    pub mix: [f32; 2],
    /// The lens: its band, its curve and the blurred read's share of the bend.
    pub lens: GlassLens,
    /// The rim of light inside the edge.
    pub rim: GlassRim,
    /// Draw the fallback fill only, with no backdrop: for a surface over something that must
    /// not show through it.
    pub fallback_only: bool,
    /// How much of the finished glass is drawn over what lies under it: 1.0 the whole, 0.0 nothing.
    /// The blur, the tone and the light fade as one, and the sharp content shows through by the
    /// rest. The fallback fades by it too.
    pub opacity: f32,
}

impl Glass {
    /// Whether [`Scene::push_glass`] keeps it where the clip shows it: its bounds and radii are finite,
    /// none of its numbers is NaN and its opacity is above 0. What is drawn for the surface alone, such as
    /// a dark shape under it, is left out when this is false.
    pub fn is_drawable(&self) -> bool {
        checked(*self).is_some()
    }
}

/// `v` within `0.0..=max`; infinities go to the nearer end. The caller has dropped NaN.
fn within(v: f32, max: f32) -> f32 {
    v.clamp(0.0, max)
}

/// The lens of `g` within its bounds: B and L within `0..=`[`MAX_GLASS_BAND_PX`], then B within
/// half the shorter side, and no band where there is no curve. The caller has dropped NaN.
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

/// The rim of `g` within its bounds. A term of no width has levels of 0, so the shader's fall-off
/// never divides by 0. The caller has dropped NaN.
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

/// The model's numbers in `g`: none may be NaN.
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

/// `g` with every number brought within its bound, or `None` when it draws nothing: a NaN
/// anywhere, a value of its bounds or radii that is not finite, or an opacity of 0.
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

/// What a glass surface reads of its backdrop: the sigma of its sharp read and of its blurred one.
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

    /// The rungs of the ladder the two mix, as bits.
    pub(crate) fn rungs(self) -> u8 {
        let [sharp, blur] = self.places();
        rungs_read(sharp) | rungs_read(blur)
    }
}

/// The reads of `g`. One that no part of the mix shows is the other's, so no blur is made for it: a
/// mix of 0 shows the blurred read alone, and one of 1 the sharp read alone.
pub(crate) fn glass_reads(g: &Glass) -> GlassReads {
    let all = |share: f32| g.mix.iter().all(|&a| a == share);
    GlassReads {
        sharp_px: if all(0.0) { g.blur_px } else { g.sharp_px },
        blur_px: if all(1.0) { g.sharp_px } else { g.blur_px },
    }
}

/// How far, in px, anything drawn can reach a pixel of `g` from a place it reads: the farther of its
/// two reads' reaches.
pub(crate) fn glass_read_px(g: &Glass) -> f32 {
    let reads = glass_reads(g);
    read_reach_px(reads.sharp_px).max(read_reach_px(reads.blur_px))
}

/// How far in from the edge the lens of `g` can move a read, in px: its band B after the CPU's
/// clamps (at most [`MAX_GLASS_BAND_PX`] and half the shorter side, 0 with no curve). The shader
/// bends by at most this and never past the middle of the surface, where the bends of two opposite
/// edges would meet in a seam. The instance carries it and the reach reads it.
pub(crate) fn glass_lens_band_px(g: &Glass) -> f32 {
    checked_lens(g).band_px
}

/// `b` grown by `by` on every side.
fn grown(b: Bounds, by: f32) -> Bounds {
    Bounds {
        x0: b.x0 - by,
        y0: b.y0 - by,
        x1: b.x1 + by,
        y1: b.y1 + by,
    }
}

/// The part of `c` its clip keeps: the pixels the glass draws.
pub(crate) fn glass_visible(c: &Clipped<Glass>) -> Bounds {
    Bounds::covered(c.item.bounds).intersect(Bounds::of(c.clip))
}

/// Where anything drawn can reach a pixel `c` draws. A pixel reads the backdrop up to the lens's
/// band B away, inward, so inside the bounds: the visible part grown by B and cut to the bounds holds
/// every place read, the blurred read's too, whose bend is at most that. That part grown by
/// [`glass_read_px`] (the half-size read, the blur's taps and the composite's read) holds what
/// those places show. Where a clip cuts the
/// surface near its rim, the rim still reads under the part the clip hides, so content there
/// counts. A glass that draws its fallback only reads no backdrop: its visible part.
pub(crate) fn glass_reach(c: &Clipped<Glass>) -> Bounds {
    let visible = glass_visible(c);
    if c.item.fallback_only {
        return visible;
    }
    let read = grown(visible, glass_lens_band_px(&c.item));
    let read = read.intersect(Bounds::covered(c.item.bounds));
    grown(read, glass_read_px(&c.item))
}

/// Where a primitive drawn before a glass surface draws, as the backdrop sees it.
fn drawn_extent<T>(c: &Clipped<T>, extent: Rect) -> Bounds {
    Bounds::covered(extent).intersect(Bounds::of(c.clip))
}

impl Scene {
    /// Adds a glass surface under the current clip. It draws after the shadows of its layer and
    /// before the rest, so its own shadow, pushed before it, draws under it, and its content,
    /// pushed after it, over it.
    ///
    /// It starts a new layer unless the current layer holds only shadows and glass, so it draws
    /// after everything pushed before it but those shadows; they are not in its backdrop. When it
    /// starts one, the new layer takes the shadows pushed right before it (its own, as a rule: an
    /// outline and a shadow), and the current layer's last shadow whatever was pushed after it, as
    /// long as nothing of a later kind in the layer meets them. When one of those shadows started that
    /// layer (an outline that meets what the shadow before it does not), the layer took the ones before
    /// it in the same way. They then draw under it and out of its
    /// backdrop too: a shadow overlaps nothing it moves past, so no pixel changes. It is placed with its reach: the part of it that its visible
    /// pixels read through the lens, grown by the blur's reach. A shadow pushed later that meets
    /// the reach starts a new layer, as one that meets a later kind's extent does.
    ///
    /// It is dropped, drawing nothing and starting no layer, when a value of its bounds or radii
    /// is not finite, when any of its numbers is NaN, when its opacity is 0 or less, or when it lies
    /// wholly outside the clip or has no area. A negative blur, sharp read, lens or band width is 0.
    /// The blur and the sharp read are at most [`MAX_GLASS_BLUR_PX`],
    /// each band width at most [`MAX_GLASS_BAND_PX`], the lens's band at most half the shorter side
    /// (0 where its curve is 0), the tone's q0, q1 and q2 within `-4..=4` and its s within `0..=4`
    /// ([`MAX_GLASS_TONE`]), each rim level within `0..=255` (0 where its width is 0), the rim's side
    /// power within `0..=16`, and every mix, floor, bend share and opacity within `0..=1`.
    ///
    /// A backend draws it as glass in a build with the crate's `glass` feature. A build without it, a device
    /// that cannot run the glass pass or is too slow for it, and a surface past one of the pass's bounds (among
    /// them how many pictures lie under it) draw a quad of its [`Glass::fallback`] fill and its border, both
    /// faded by [`Glass::opacity`], in the surface's place in the draw order.
    pub fn push_glass(&mut self, g: Glass) {
        if let Some(c) = self.clipped_glass(g) {
            self.place_glass(&c);
            self.glass.push(c);
        }
    }

    /// The rectangle, in px, whose content can show through `g` if it were pushed now: the part of
    /// it that its pixels inside the current clip read through the lens (some of it can lie outside
    /// the clip), grown by the blur's reach, from the values as
    /// [`Scene::push_glass`] holds them to their bounds. Nothing outside it changes a pixel of the
    /// glass. [`Glass::fallback_only`] is not read, so a caller asks before it decides that flag.
    /// `None` when [`Scene::push_glass`] drops `g`. It changes nothing.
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

    /// `g` as the scene keeps it: its numbers within their bounds, under the current clip and
    /// darken. `None` when it cannot be drawn ([`checked`]) or nothing of it is inside the clip.
    fn clipped_glass(&self, g: Glass) -> Option<Clipped<Glass>> {
        let c = Clipped {
            item: checked(g)?,
            clip: self.clip(),
            darken: self.darken,
        };
        (!glass_visible(&c).is_empty()).then_some(c)
    }

    /// [`Scene::place`] for a glass surface: a new layer when any later kind is in the current
    /// layer, and its extent recorded as its reach.
    fn place_glass(&mut self, c: &Clipped<Glass>) {
        let k = kind_index(Kind::Glass);
        if self.drawn[k + 1..].iter().any(|later| !later.is_empty()) {
            // They draw under the glass, out of its backdrop.
            self.new_layer_from(self.own_shadows(self.shadow_run.max(1)));
        }
        self.shadow_run = 0;
        self.drawn[k] = self.drawn[k].union(glass_reach(c));
        self.painted = self.painted.union(glass_visible(c));
    }

    /// Starts a new layer that takes the current layer's last `shadows` shadows with it.
    pub(super) fn new_layer_from(&mut self, shadows: u32) {
        self.new_layer();
        if let Some(starts) = self.layers.last_mut() {
            starts[kind_index(Kind::Shadow)] -= shadows;
        }
    }

    /// How many of the current layer's last shadows, of `most`, a layer started now can take with it:
    /// up to the first that something of a later kind of the layer covers. Uncovered, they may draw
    /// after the rest of the layer with no pixel changed. A surface's own shadows, pushed just before
    /// it, always have nothing over them.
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
        // At most the layer's shadows, whose count is a `u32`.
        own.count() as u32
    }

    /// Where each kind's list starts in the layer that holds glass `i`: what is drawn before
    /// that layer is the instances below these indices.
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

    /// How many instances drawn before the layer of glass `i` meet `reach`: what its backdrop
    /// draws. Earlier glass counts, drawn as its fallback, and every picture, whether or not its slot holds
    /// a texture. It allocates nothing.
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

/// The axis-aligned box of a line's capsule and its feather.
fn line_box(l: &super::Line) -> Rect {
    let reach = line_half_width(l.width) + LINE_FEATHER_PAD;
    let x0 = l.from[0].min(l.to[0]) - reach;
    let y0 = l.from[1].min(l.to[1]) - reach;
    Rect {
        x: x0,
        y: y0,
        w: l.from[0].max(l.to[0]) + reach - x0,
        h: l.from[1].max(l.to[1]) + reach - y0,
    }
}
