use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::backend::TextureSlot;
use crate::color::Rgba;
use crate::geometry::Rect;

mod glass;
mod picture;

#[cfg(test)]
pub(crate) use glass::glass_read_px;
pub use glass::{Glass, GlassLens, GlassRim, MAX_GLASS_BAND_PX, MAX_GLASS_BLUR_PX, MAX_GLASS_TONE};
pub(crate) use glass::{glass_lens_band_px, glass_reach, glass_reads, glass_visible};
pub use picture::Picture;

/// A rounded rectangle, filled, with an optional border inside its edge. Everything is in
/// physical pixels; edges are antialiased over 1 px.
pub struct Quad {
    /// The rectangle.
    pub bounds: Rect,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left. The shader limits each to
    /// half the shorter side.
    pub radii: [f32; 4],
    /// The fill, inside the border.
    pub fill: Rgba,
    /// How far the border reaches in from the edge; 0 draws none.
    pub border_width: f32,
    /// The border's colour.
    pub border: Rgba,
}

/// A drop shadow: a rounded rectangle blurred by a Gaussian. Everything is in physical pixels.
pub struct Shadow {
    /// The unblurred rectangle; the blur reaches [`shadow_spread`]`(blur)` past it, or less where
    /// [`Scene::push_shadow`] cuts the faint tail.
    pub bounds: Rect,
    /// The corner radius, the same at every corner; the shader limits it to half the shorter
    /// side.
    pub radius: f32,
    /// The Gaussian's sigma; 0 draws a hard edge.
    pub blur: f32,
    /// The shadow's colour at its densest.
    pub color: Rgba,
}

/// How far a shadow's blur reaches past its bounds: the shader draws it out to 3 sigma. In
/// whatever unit `blur` is in (px here, dp for a caller culling in dp); a negative blur is 0.
pub fn shadow_spread(blur: f32) -> f32 {
    3.0 * blur.max(0.0)
}

/// What the shadow shader leaves of its Gaussian tail beyond `k` sigma, in coverage: the shader's
/// own `erf` approximation (`shadow.wgsl`), so the cap below skips what the shader would draw.
fn shadow_tail(k: f32) -> f32 {
    let a = k * std::f32::consts::FRAC_1_SQRT_2;
    let poly = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    0.5 / (poly * poly * poly * poly)
}

/// The least tail alpha times coverage that can still change an 8-bit pixel: half a level.
const MIN_VISIBLE_ALPHA: f32 = 1.0 / 512.0;

/// The margin a capped shadow keeps past its cap, in px: the clip is snapped to whole pixels.
const SHADOW_CAP_MARGIN_PX: f32 = 1.0;

/// How far past its bounds a shadow of sigma `blur` (px) and colour alpha `alpha` draws, in px.
///
/// The coverage of a pixel more than `k` sigma outside a straight edge is at most the Gaussian's
/// tail beyond `k` sigma, and a rounded corner only lowers it. A pixel's colour is
/// `alpha * coverage` of the shadow colour over its backdrop, and a change under half a level in
/// the linear value cannot move an 8-bit sRGB result, whatever the backdrop is. So the shadow
/// stops at the `k` where `alpha * tail(k)` falls under 1/512: about 2.34 sigma for an alpha of
/// 0.2 and 2.74 for 0.6. It never reaches past [`shadow_spread`] (3 sigma), which a sigma under
/// 1.5 px, with the margin, would.
pub(crate) fn shadow_reach(blur: f32, alpha: u8) -> f32 {
    let full = shadow_spread(blur);
    let allowed = MIN_VISIBLE_ALPHA * 255.0 / f32::from(alpha.max(1));
    let (mut low, mut high) = (0.0_f32, 3.0_f32);
    for _ in 0..16 {
        let mid = 0.5 * (low + high);
        if shadow_tail(mid) > allowed {
            low = mid;
        } else {
            high = mid;
        }
    }
    full.min(high * blur.max(0.0) + SHADOW_CAP_MARGIN_PX)
}

/// The rectangle a shadow's blur reaches: its bounds grown by [`shadow_spread`] on every side.
pub(crate) fn shadow_extent(s: &Shadow) -> Rect {
    grow(s.bounds, shadow_spread(s.blur))
}

/// `r` grown by `by` on every side.
fn grow(r: Rect, by: f32) -> Rect {
    Rect {
        x: r.x - by,
        y: r.y - by,
        w: r.w + 2.0 * by,
        h: r.h + 2.0 * by,
    }
}

/// A glyph or icon mask from the grey atlas, tinted with one colour.
pub struct Glyph {
    /// Where it is drawn, in physical pixels.
    pub bounds: Rect,
    /// Source rectangle in atlas pixels.
    pub uv: Rect,
    /// The text colour; the atlas's coverage scales its alpha.
    pub color: Rgba,
}

/// A glyph drawn with its own colors (an emoji) from the color atlas. The text color does not
/// tint it; only its alpha applies, as `opacity`.
pub struct ColorGlyph {
    /// Where it is drawn, in physical pixels.
    pub bounds: Rect,
    /// Source rectangle in color-atlas pixels.
    pub uv: Rect,
    /// 0 is transparent, 255 opaque.
    pub opacity: u8,
}

/// A straight segment with round caps, in physical px.
///
/// The shader draws every pixel within `width / 2` of the segment from `from` to `to` (a
/// capsule), antialiased over 1 px; a zero-length line is a dot of diameter `width`. A line
/// thinner than 1 px is drawn 1 px wide and proportionally fainter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// One end, `[x, y]`.
    pub from: [f32; 2],
    /// The other end, `[x, y]`.
    pub to: [f32; 2],
    /// The stroke's width. [`Scene::push_line`] draws a width past [`MAX_LINE_WIDTH_PX`] at
    /// `MAX_LINE_WIDTH_PX`, and drops a line whose width is 0 or less or not finite.
    pub width: f32,
    /// The stroke's colour.
    pub color: Rgba,
}

/// The widest line [`Scene::push_line`] draws, in physical px; wider ones are narrowed to it.
pub const MAX_LINE_WIDTH_PX: f32 = 4096.0;

/// How far past its half-width a line's quad reaches, in px. Coverage ends half a pixel past
/// the stroke's edge (line.wgsl), so 1 px holds the feather with room to spare. The vertex
/// shader uses the same value.
pub(crate) const LINE_FEATHER_PAD: f32 = 1.0;

/// Lines are cut to `-LINE_SPACE..LINE_SPACE` on both axes (grown by their half-width and
/// pad), clip or no clip. No framebuffer is that large (phones allow 16,384 px at most today),
/// and an f32 there still resolves 1/128 px, so the shader keeps sub-pixel precision however
/// far away the endpoints were.
pub(crate) const LINE_SPACE: f32 = 65536.0;

/// Half the width a line is drawn with. A line thinner than a pixel is drawn 1 px wide and
/// fainter instead (see [`line_alpha_scale`]): narrower capsules land on pixel centres or
/// between them as they move, and shimmer.
pub(crate) fn line_half_width(width: f32) -> f32 {
    width.max(1.0) * 0.5
}

/// What a line's premultiplied colour is scaled by, so a thin line drawn 1 px wide covers as
/// much as its real width would.
pub(crate) fn line_alpha_scale(width: f32) -> f32 {
    width.min(1.0)
}

/// Primitive kinds, in the order a layer draws them. Glass draws right after shadows: a glass
/// surface is a background its content sits on, and its own shadow draws under it. Pictures
/// draw over quads (a card's cover
/// over its background), lines over pictures (a chart over its card) and under text. Color
/// glyphs draw in the text slot, right after the grey glyphs; they are a kind of their own
/// because they use another pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Kind {
    /// [`Shadow`]s.
    Shadow,
    /// [`Glass`] surfaces.
    Glass,
    /// [`Quad`]s.
    Quad,
    /// [`Picture`]s.
    Picture,
    /// [`Line`]s.
    Line,
    /// Grey-atlas [`Glyph`]s.
    Glyph,
    /// Colour-atlas [`ColorGlyph`]s.
    ColorGlyph,
}

impl Kind {
    /// The position of this kind's entry in the arrays [`Scene::instance_counts`] and
    /// [`Scene::instance_capacities`] return, in [`Kind`]'s order, below [`INSTANCE_KINDS`]. A
    /// new kind can move the positions of the kinds after it, so index the counts with this,
    /// not with a number.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Kind::Shadow => 0,
            Kind::Glass => 1,
            Kind::Quad => 2,
            Kind::Picture => 3,
            Kind::Line => 4,
            Kind::Glyph => 5,
            Kind::ColorGlyph => 6,
        }
    }
}

/// The number of primitive kinds the scene batches: one per [`Kind`], so one instance array
/// each. It is the length of the arrays [`Scene::instance_counts`] and
/// [`Scene::instance_capacities`] return, whose entries follow [`Kind`]'s order: shadows,
/// glass, quads, pictures, lines, glyphs, colour glyphs.
pub const INSTANCE_KINDS: usize = 7;

/// A contiguous run of instances of one kind; `range` indexes the matching
/// vector in [`crate::testing::InstanceData`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    /// What the instances are.
    pub kind: Kind,
    /// Their indices in that kind's array, end exclusive.
    pub range: Range<u32>,
}

/// The clip when none is pushed. It is far larger than any surface, so the
/// shaders need no separate "unclipped" case.
pub const NO_CLIP: Rect = Rect {
    x: -1e9,
    y: -1e9,
    w: 2e9,
    h: 2e9,
};

/// A primitive and the clip rectangle it was pushed under.
pub(crate) struct Clipped<T> {
    pub item: T,
    pub clip: Rect,
    /// The scene's darken when the primitive was pushed, in steps of 1/255.
    pub darken: u8,
}

/// Edges of a rectangle. Empty when `x0 >= x1` or `y0 >= y1`, which also
/// covers NaN, since every comparison with NaN is false.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    pub(crate) x0: f32,
    pub(crate) y0: f32,
    pub(crate) x1: f32,
    pub(crate) y1: f32,
}

impl Bounds {
    const EMPTY: Self = Self {
        x0: f32::INFINITY,
        y0: f32::INFINITY,
        x1: f32::NEG_INFINITY,
        y1: f32::NEG_INFINITY,
    };

    /// The rectangle's edges as given: a negative size makes it empty.
    pub(crate) fn of(r: Rect) -> Self {
        Self {
            x0: r.x,
            y0: r.y,
            x1: r.x + r.w,
            y1: r.y + r.h,
        }
    }

    /// The area a primitive covers. A negative width or height is rasterised leftwards or
    /// upwards, so the edges are ordered first. (The quad shader writes about zero alpha
    /// there once the negative extent is 1 px or more.)
    pub(crate) fn covered(r: Rect) -> Self {
        let (x, y) = (r.x + r.w, r.y + r.h);
        Self {
            x0: r.x.min(x),
            y0: r.y.min(y),
            x1: r.x.max(x),
            y1: r.y.max(y),
        }
    }

    pub(crate) fn is_empty(self) -> bool {
        !(self.x0 < self.x1 && self.y0 < self.y1)
    }

    pub(crate) fn intersect(self, o: Self) -> Self {
        Self {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        }
    }

    fn union(self, o: Self) -> Self {
        if o.is_empty() {
            return self;
        }
        Self {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    fn overlaps(self, o: Self) -> bool {
        !self.intersect(o).is_empty()
    }
}

impl Default for Bounds {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// `a ∩ b`; disjoint rectangles give an empty (zero-size) rectangle.
fn intersect(a: Rect, b: Rect) -> Rect {
    let i = Bounds::of(a).intersect(Bounds::of(b));
    let x = i.x0;
    let y = i.y0;
    Rect {
        x,
        y,
        w: (i.x1 - x).max(0.0),
        h: (i.y1 - y).max(0.0),
    }
}

/// How far outside an edge's range a computed crossing may land and still count, in px; it
/// is then moved onto the range. Crossings come out within 1e-10 px of the true ones, so this
/// only absorbs rounding at a corner, where a line through the corner could otherwise miss
/// both of the corner's edges.
const CROSSING_SLACK: f64 = 1e-6;

/// `v` moved onto `lo..=hi` when it is at most [`CROSSING_SLACK`] outside, else `None` (also
/// for NaN).
fn onto_edge(v: f64, lo: f64, hi: f64) -> Option<f64> {
    (v >= lo - CROSSING_SLACK && v <= hi + CROSSING_SLACK).then(|| v.max(lo).min(hi))
}

/// The part of the segment `from`..`to` inside `b` (edges included), or `None` when none of
/// it is. An endpoint inside `b` is returned unchanged, bit for bit.
///
/// Exact for every finite input, up to the final rounding to f32. Interpolating `from + t *
/// delta` between two far endpoints would cancel: with endpoints near ±`f32::MAX`, f64 loses
/// everything below about 1e22 px. So a cut end always lies on a box edge, takes that
/// coordinate as the edge value exactly, and gets the other one in one of two ways:
///
/// - **One end inside:** by Liang–Barsky from the inside end. Its coordinates, its distance
///   to the edge and the step along the other axis are all box-sized, so nothing cancels.
///   The first edge the ray meets is always found, so such a segment is never dropped,
///   reversed or shrunk, corners included.
/// - **Both ends outside:** from the line `a x + b y + c = 0` with `a = y0 - y1` and
///   `b = x1 - x0` (each rounded once), and `c = x0 y1 - x1 y0`, whose products of two f32
///   are exact in f64, so `c` is rounded once too. A crossing that lands within
///   [`CROSSING_SLACK`] of an edge's range counts, moved onto it, so a line through a corner
///   keeps that crossing. The first and last crossings along the segment are its ends, if
///   the segment reaches them.
///
/// Either way the other coordinate is a few f64 roundings of box-sized terms from the true
/// line: under 1e-10 px. Storing it as f32 adds at most half an f32 step at |coordinate| <=
/// 67,585 px (`LINE_SPACE` plus the widest reach), 1/256 px. So the worst case is about
/// 0.004 px.
fn cut_segment(from: [f32; 2], to: [f32; 2], b: Bounds) -> Option<([f32; 2], [f32; 2])> {
    let inside = |p: [f32; 2]| p[0] >= b.x0 && p[0] <= b.x1 && p[1] >= b.y0 && p[1] <= b.y1;
    match (inside(from), inside(to)) {
        (true, true) => return Some((from, to)),
        (true, false) => return Some((from, leave_box(from, to, b))),
        (false, true) => return Some((leave_box(to, from, b), to)),
        (false, false) => {}
    }
    // Both ends beyond the same edge (a dot outside is one of these): nothing inside.
    let beyond = (from[0] < b.x0 && to[0] < b.x0)
        || (from[0] > b.x1 && to[0] > b.x1)
        || (from[1] < b.y0 && to[1] < b.y0)
        || (from[1] > b.y1 && to[1] > b.y1);
    if beyond {
        return None;
    }
    let [x0, y0, x1, y1] = [from[0], from[1], to[0], to[1]].map(f64::from);
    let [bx0, by0, bx1, by1] = [b.x0, b.y0, b.x1, b.y1].map(f64::from);
    let (la, lb) = (y0 - y1, x1 - x0);
    let lc = x0 * y1 - x1 * y0;
    // Position along the segment's direction (lb, -la): grows from `from` to `to`. Its
    // rounding at huge endpoints is far smaller than their distance from the box.
    let along = |x: f64, y: f64| x * lb - y * la;
    // Where the whole line crosses the box's boundary: the first and last crossing.
    let mut entry: Option<(f64, [f64; 2])> = None;
    let mut exit: Option<(f64, [f64; 2])> = None;
    let mut crossing = |x: f64, y: f64| {
        let s = along(x, y);
        if entry.is_none_or(|(e, _)| s < e) {
            entry = Some((s, [x, y]));
        }
        if exit.is_none_or(|(e, _)| s > e) {
            exit = Some((s, [x, y]));
        }
    };
    if lb != 0.0 {
        for x in [bx0, bx1] {
            // A horizontal line keeps its y exactly.
            let y = if y0 == y1 { y0 } else { -(la * x + lc) / lb };
            if let Some(y) = onto_edge(y, by0, by1) {
                crossing(x, y);
            }
        }
    }
    if la != 0.0 {
        for y in [by0, by1] {
            let x = if x0 == x1 { x0 } else { -(lb * y + lc) / la };
            if let Some(x) = onto_edge(x, bx0, bx1) {
                crossing(x, y);
            }
        }
    }
    // The line misses the box.
    let ((s_entry, entry), (s_exit, exit)) = (entry?, exit?);
    // Both ends are outside: the segment reaches the box only if `from` is not past the exit
    // and `to` is not before the entry.
    if along(x0, y0) > s_exit || along(x1, y1) < s_entry {
        return None;
    }
    let to_f32 = |p: [f64; 2]| p.map(|v| v as f32);
    Some((to_f32(entry), to_f32(exit)))
}

/// Where the segment from `inside` (in `b`) towards `outside` (not in `b`) leaves `b`, by
/// Liang–Barsky from the inside end: the first edge the ray meets, whose coordinate the
/// result takes exactly. Every term is box-sized, so nothing cancels however far `outside`
/// is.
fn leave_box(inside: [f32; 2], outside: [f32; 2], b: Bounds) -> [f32; 2] {
    let p = inside.map(f64::from);
    let d = [f64::from(outside[0]) - p[0], f64::from(outside[1]) - p[1]];
    let lo = [f64::from(b.x0), f64::from(b.y0)];
    let hi = [f64::from(b.x1), f64::from(b.y1)];
    // (t, axis, edge) of the first edge met; t >= 0 because `inside` is inside.
    let mut first: Option<(f64, usize, f64)> = None;
    for axis in 0..2 {
        let edge = if d[axis] > 0.0 {
            hi[axis]
        } else if d[axis] < 0.0 {
            lo[axis]
        } else {
            continue;
        };
        let t = (edge - p[axis]) / d[axis];
        if first.is_none_or(|(best, _, _)| t < best) {
            first = Some((t, axis, edge));
        }
    }
    // `outside` differs from `inside`, so some axis moves; kept total anyway.
    let Some((t, axis, edge)) = first else {
        return inside;
    };
    let other = 1 - axis;
    let mut q = [0.0; 2];
    q[axis] = edge;
    // Within the box by construction; the clamp only absorbs rounding.
    q[other] = (p[other] + t * d[other]).max(lo[other]).min(hi[other]);
    q.map(|v| v as f32)
}

/// Whether any of `values` is NaN: a quad or shadow with a NaN in its shape is dropped.
fn holds_nan(values: &[f32]) -> bool {
    values.iter().any(|v| v.is_nan())
}

/// The position of `kind`'s array among the instance arrays, in [`Kind`]'s order.
pub(crate) fn kind_index(kind: Kind) -> usize {
    kind.index()
}

/// Display list in physical pixels. Layers draw in order; inside a layer
/// every shadow draws first, then every glass surface, then every quad, then
/// every picture, then every line, then every glyph, then every color glyph.
///
/// Pushes keep painter's order: a primitive that would draw under an earlier
/// primitive of a later kind in the current layer, and overlaps it, starts a
/// new layer. Anything else joins the current layer, so a list of cards
/// stays a few batches however long it is.
///
/// Clips are axis-aligned rectangles with hard edges. Rounded clips are not
/// supported: a rounded container clips its children to its bounding box.
///
/// A glass surface ([`Scene::push_glass`]) starts a new layer unless the current one holds only
/// shadows and glass, and is placed by its reach, not its bounds. So the shadows in a glass
/// surface's own layer draw under it and are not in its backdrop. A glass surface's own shadows,
/// pushed just before it, are always among them: when the surface starts a new layer, that layer
/// takes the shadows pushed since the last primitive of another kind, or else the current layer's
/// last one, as long as nothing of a later kind in that layer meets them; and a shadow that starts a
/// layer takes the shadows pushed right before it along in the same way. So an earlier quad apart
/// from the surface, then its shadows, then the surface keep the shadows out of the backdrop, as
/// shadows then the surface in a layer of
/// shadows do. The rule reads only the last shadows and what covers them, not who pushed them: a
/// shadow with nothing over it that is not the surface's own moves too (a card's shadow whose
/// card the clip dropped, leaving a sliver of shadow inside the clip, before a surface with no
/// shadow), and draws under the surface instead of in its backdrop; a shadow with something
/// over it stays, in the backdrop where it meets the reach. Every shadow of the layer a glass
/// surface starts is out of the backdrop of every surface of that layer, its own or not.
/// Primitives entirely outside the current clip are dropped on push. So is a quad or shadow
/// with a NaN in its shape (a quad's radius or border width, a shadow's radius or blur): a
/// shader's result for NaN is undefined, so it could not be drawn any one way.
///
/// Told the frame's clear colour ([`Scene::set_clear_color`]), the scene also drops a quad
/// that cannot change a pixel: a background in the clear colour with nothing drawn under it.
/// It decides by paint order, from the union of everything pushed before, never by which
/// element holds which. Under a darken ([`Scene::set_darken`]) it drops none: a darkened
/// background is no longer the clear colour on screen.
#[derive(Default)]
pub struct Scene {
    pub(crate) shadows: Vec<Clipped<Shadow>>,
    /// Numbers already checked and clamped by [`Scene::push_glass`].
    pub(crate) glass: Vec<Clipped<Glass>>,
    pub(crate) quads: Vec<Clipped<Quad>>,
    /// Shape and slot already checked by [`Scene::push_picture`].
    pub(crate) pictures: Vec<Clipped<Picture>>,
    /// Width already checked and clamped by [`Scene::push_line`].
    pub(crate) lines: Vec<Clipped<Line>>,
    pub(crate) glyphs: Vec<Clipped<Glyph>>,
    pub(crate) color_glyphs: Vec<Clipped<ColorGlyph>>,
    /// Start indices of each layer after the first, indexed by [`kind_index`].
    layers: Vec<[u32; INSTANCE_KINDS]>,
    /// Each entry is already intersected with the ones below it.
    clips: Vec<Rect>,
    /// Union of the clipped extents of each kind pushed to the current layer,
    /// indexed by [`kind_index`].
    drawn: [Bounds; INSTANCE_KINDS],
    /// Union of the clipped extents of everything pushed since the last [`Scene::clear`], of
    /// every kind and layer: where a pixel may differ from the clear colour.
    painted: Bounds,
    /// How many shadows were pushed since the last primitive of another kind: the next glass
    /// surface's own.
    shadow_run: usize,
    /// The colour the surface is cleared to ([`Scene::set_clear_color`]).
    clear_color: Option<Rgba>,
    /// The darken the next primitive is stored with ([`Scene::set_darken`]), in steps of 1/255.
    darken: u8,
    /// Changed by each [`Scene::clear`], for the marks.
    content: ContentId,
}

/// Names what a scene holds from one [`Scene::clear`] to the next: no two in a process are equal.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ContentId(u64);

impl Default for ContentId {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        ContentId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Where a scene stood when [`Scene::mark`] was called: how many primitives of each kind and how
/// many layers it had, and the extents they covered. It holds no primitive.
#[derive(Clone, Copy)]
pub struct SceneMark {
    content: ContentId,
    ends: [u32; INSTANCE_KINDS],
    layers: usize,
    clips: usize,
    drawn: [Bounds; INSTANCE_KINDS],
    painted: Bounds,
    shadow_run: usize,
}

/// The extents and the counts tell where text was and how much, so none is printed.
impl std::fmt::Debug for SceneMark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneMark").finish_non_exhaustive()
    }
}

/// The alpha byte of a black layer of alpha `darken`: the steps of 1/255 that `set_darken` takes,
/// 0 for a value below 0 or not a number and 255 for one above 1. The same rounding as the alpha
/// of a black quad made from a fraction (`(a * 255.0).round()`).
fn darken_byte(darken: f32) -> u8 {
    if darken.is_nan() {
        return 0;
    }
    (darken.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// What a primitive's linear premultiplied red, green and blue are multiplied by under `byte`
/// steps of darken: the `1 - srcA` the blend unit gives the page under a black quad of that
/// alpha. Exactly 1.0 at 0, and 0.0 at 255.
pub(crate) fn darken_factor(byte: u8) -> f32 {
    1.0 - f32::from(byte) / 255.0
}

fn len32<T>(v: &[T]) -> u32 {
    u32::try_from(v.len()).expect("scene exceeds u32::MAX instances")
}

impl Scene {
    /// Adds a quad under the current clip. One wholly outside the clip, or of no area (or
    /// NaN), is dropped, and so is one with a NaN radius or border width (see [`Scene`]).
    ///
    /// After [`Self::set_clear_color`], and under no darken ([`Self::set_darken`]), a quad that
    /// changes no pixel is dropped as well: one filled with exactly the clear colour, opaque,
    /// with no border that shows and no infinite number in its shape, whose clipped extent
    /// meets nothing pushed since the last [`Self::clear`] (the scene keeps one bounding box of
    /// all of it, so this errs towards keeping). A dropped quad starts no layer and covers
    /// nothing for later quads, so a stack of such backgrounds is dropped whole.
    pub fn push_quad(&mut self, q: Quad) {
        if holds_nan(&q.radii) || q.border_width.is_nan() {
            return;
        }
        // A darkened quad is kept whatever its colour: darkened, it is not the clear colour on
        // screen. Then the colour: a quad of any other colour (and any quad of a scene told
        // none) costs one comparison here.
        if self.darken == 0 && self.clear_color == Some(q.fill) && self.paints_nothing(&q) {
            return;
        }
        if let Some(clip) = self.place(Kind::Quad, q.bounds) {
            self.quads.push(Clipped {
                item: q,
                clip,
                darken: self.darken,
            });
        }
    }

    /// Adds a shadow under the current clip. One whose blurred extent is wholly outside the
    /// clip, or of no area (or NaN), is dropped, and so is one whose blur or radius is NaN (see
    /// [`Scene`]). A negative blur draws a hard edge, as 0 does. The shadow draws no farther
    /// than where its colour's alpha times the Gaussian's tail is under half a level (up to
    /// [`shadow_spread`]): the clip it is stored with ends there, so the pixels past it are not
    /// shaded.
    pub fn push_shadow(&mut self, s: Shadow) {
        let reach = shadow_reach(s.blur, s.color.3);
        self.push_shadow_reaching(s, reach);
    }

    /// [`Scene::push_shadow`] with the shadow's reach past its bounds given, in px.
    pub(crate) fn push_shadow_reaching(&mut self, s: Shadow, reach: f32) {
        if holds_nan(&[s.blur, s.radius]) {
            return;
        }
        let drawn = grow(s.bounds, reach);
        if let Some(clip) = self.place(Kind::Shadow, drawn) {
            // A reach of the whole spread leaves the clip as it was.
            let clip = if reach < shadow_spread(s.blur) {
                intersect(clip, drawn)
            } else {
                clip
            };
            self.shadows.push(Clipped {
                item: s,
                clip,
                darken: self.darken,
            });
        }
    }

    /// Drops a line that cannot draw: an endpoint or the width not finite, the width 0 or
    /// less, or a transparent colour. The width is clamped to [`MAX_LINE_WIDTH_PX`].
    ///
    /// The segment is cut to the current clip (and to ±65,536 px) grown by the drawn
    /// half-width and the feather pad, so a line's endpoints stay near the screen, where an
    /// f32 is precise, however long it is. Every pixel inside the clip is exactly as covered
    /// as by the whole segment: a point of the segment outside the grown box is farther than
    /// the stroke reaches from any pixel inside the clip. An endpoint inside the box is kept
    /// bit for bit, round cap and all; a segment wholly outside it is dropped.
    pub fn push_line(&mut self, l: Line) {
        let finite = l.from.iter().chain(&l.to).all(|v| v.is_finite()) && l.width.is_finite();
        if !finite || l.width <= 0.0 || l.color.3 == 0 {
            return;
        }
        let width = l.width.min(MAX_LINE_WIDTH_PX);
        // Every pixel the shader covers lies within the drawn half-width plus half a pixel
        // of the segment; the pad holds that with room to spare.
        let reach = line_half_width(width) + LINE_FEATHER_PAD;
        let space = Rect {
            x: -LINE_SPACE,
            y: -LINE_SPACE,
            w: 2.0 * LINE_SPACE,
            h: 2.0 * LINE_SPACE,
        };
        let b = Bounds::of(intersect(self.clip(), space));
        let grown = Bounds {
            x0: b.x0 - reach,
            y0: b.y0 - reach,
            x1: b.x1 + reach,
            y1: b.y1 + reach,
        };
        let Some((from, to)) = cut_segment(l.from, l.to, grown) else {
            return;
        };
        let l = Line {
            from,
            to,
            width,
            ..l
        };
        // The axis-aligned box of the capsule and its feather.
        let x0 = from[0].min(to[0]) - reach;
        let y0 = from[1].min(to[1]) - reach;
        let extent = Rect {
            x: x0,
            y: y0,
            w: from[0].max(to[0]) + reach - x0,
            h: from[1].max(to[1]) + reach - y0,
        };
        if let Some(clip) = self.place(Kind::Line, extent) {
            self.lines.push(Clipped {
                item: l,
                clip,
                darken: self.darken,
            });
        }
    }

    /// Adds a grey glyph under the current clip. One wholly outside the clip, or of no area
    /// (or NaN), is dropped.
    ///
    /// The renderer maps the `uv` source rectangle across the bounds in proportion. A glyph
    /// whose bounds are the same size as its `uv` rectangle (1:1) is read by the nearest texel,
    /// and when its bounds are whole pixels each pixel centre is at the middle of a texel; the
    /// text layout of `framebind-text` makes such glyphs: it floors the pen position, adds
    /// whole-pixel bearings, and sizes the bounds from the atlas entry. A glyph 1:1 pushed any
    /// other way, at a fractional origin, may have a texel edge under a pixel centre, and the
    /// texel read there can be the neighbouring one. A glyph whose bounds differ in size from
    /// its `uv` rectangle in width or height (a scaled glyph, `TextPainter::draw_layout_scaled`)
    /// is read with a linear filter, which blends the four texels around the point each pixel
    /// maps to and reads one texel past the rectangle's edge: the atlas must leave that texel
    /// empty (the glyph atlas of `framebind-text` leaves an empty pixel on every side of an
    /// entry). The renderer decides this from the two sizes alone, so a glyph pushed with
    /// sizes that differ by rounding is read linearly too.
    pub fn push_glyph(&mut self, g: Glyph) {
        if let Some(clip) = self.place(Kind::Glyph, g.bounds) {
            self.glyphs.push(Clipped {
                item: g,
                clip,
                darken: self.darken,
            });
        }
    }

    /// Color glyphs keep painter's order with grey glyphs too: a grey glyph pushed over an
    /// earlier color glyph of the layer starts a new layer, like a quad over a glyph.
    pub fn push_color_glyph(&mut self, g: ColorGlyph) {
        if let Some(clip) = self.place(Kind::ColorGlyph, g.bounds) {
            self.color_glyphs.push(Clipped {
                item: g,
                clip,
                darken: self.darken,
            });
        }
    }

    /// Clips everything pushed until the matching [`Self::pop_clip`] to `rect`
    /// (in physical pixels), intersected with the current clip.
    pub fn push_clip(&mut self, rect: Rect) {
        let clip = intersect(self.clip(), rect);
        self.clips.push(clip);
    }

    /// Restores the clip from before the last [`Self::push_clip`]. A no-op
    /// when no clip is pushed.
    pub fn pop_clip(&mut self) {
        self.clips.pop();
    }

    /// The clip the next primitive gets: [`NO_CLIP`] when none is pushed.
    pub fn clip(&self) -> Rect {
        self.clips.last().copied().unwrap_or(NO_CLIP)
    }

    /// Starts a new layer when a primitive of `kind` covering `extent` would
    /// otherwise draw under something it overlaps, records its extent, and
    /// returns the clip it is drawn with. `None` when nothing of it is
    /// visible (outside the clip, zero-sized or NaN): the caller drops it, so
    /// it is never uploaded. Constant time: only the union of each kind's
    /// extents is kept, which can split a layer needlessly but never reorders
    /// overlapping primitives.
    fn place(&mut self, kind: Kind, extent: Rect) -> Option<Rect> {
        let clip = self.clip();
        let covered = Bounds::covered(extent);
        // Checked before intersecting: `f32::max` and `min` would replace a
        // NaN edge with the clip's edge.
        if covered.is_empty() {
            return None;
        }
        let drawn = covered.intersect(Bounds::of(clip));
        if drawn.is_empty() {
            return None;
        }
        let k = kind_index(kind);
        if self.drawn[k + 1..]
            .iter()
            .any(|later| later.overlaps(drawn))
        {
            // A shadow brings the ones pushed right before it: they may all be the next glass surface's.
            let run = if kind == Kind::Shadow {
                self.own_shadows(self.shadow_run)
            } else {
                0
            };
            self.new_layer_from(run);
        }
        self.drawn[k] = self.drawn[k].union(drawn);
        self.painted = self.painted.union(drawn);
        self.shadow_run = match kind {
            Kind::Shadow => self.shadow_run + 1,
            _ => 0,
        };
        Some(clip)
    }

    /// Starts a new layer that draws above everything pushed so far.
    pub fn new_layer(&mut self) {
        let starts = self.ends();
        self.layers.push(starts);
        self.drawn = [Bounds::EMPTY; INSTANCE_KINDS];
    }

    /// Notes where the scene stands, for [`Self::rewind`]. It allocates nothing.
    #[must_use]
    pub fn mark(&self) -> SceneMark {
        SceneMark {
            content: self.content,
            ends: self.ends(),
            layers: self.layers.len(),
            clips: self.clips.len(),
            drawn: self.drawn,
            painted: self.painted,
            shadow_run: self.shadow_run,
        }
    }

    /// Takes back every primitive pushed and every layer started since `mark`, which this scene
    /// gave since its last [`Self::clear`]: what is pushed next is placed as if they had never
    /// been. The clip, the darken and the clear colour are left as they are, so the caller has
    /// popped every clip it pushed since. It allocates nothing. The bytes of what is taken back
    /// stay in the lists' room, as after [`Self::clear`], and [`Self::wipe`] overwrites them.
    ///
    /// A mark of another scene, one from before the last [`Self::clear`], or one made after the
    /// mark of an earlier `rewind` takes nothing back: the scene stays as it is, and a debug build
    /// panics.
    pub fn rewind(&mut self, mark: SceneMark) {
        let is_own = self.holds(&mark);
        debug_assert!(is_own, "a mark of something else than the scene holds");
        if !is_own {
            return;
        }
        debug_assert_eq!(self.clips.len(), mark.clips, "a clip pushed since the mark");
        let [shadows, glass, quads, pictures, lines, glyphs, color_glyphs] =
            mark.ends.map(|end| end as usize);
        self.shadows.truncate(shadows);
        self.glass.truncate(glass);
        self.quads.truncate(quads);
        self.pictures.truncate(pictures);
        self.lines.truncate(lines);
        self.glyphs.truncate(glyphs);
        self.color_glyphs.truncate(color_glyphs);
        self.layers.truncate(mark.layers);
        self.drawn = mark.drawn;
        self.painted = mark.painted;
        self.shadow_run = mark.shadow_run;
    }

    /// Whether the scene still holds all it held when it gave `mark`.
    fn holds(&self, mark: &SceneMark) -> bool {
        let is_longer = |(now, then): (&u32, &u32)| now >= then;
        mark.content == self.content
            && self.ends().iter().zip(&mark.ends).all(is_longer)
            && self.layers.len() >= mark.layers
    }

    /// The length of each kind's vector, indexed by [`kind_index`].
    fn ends(&self) -> [u32; INSTANCE_KINDS] {
        [
            len32(&self.shadows),
            len32(&self.glass),
            len32(&self.quads),
            len32(&self.pictures),
            len32(&self.lines),
            len32(&self.glyphs),
            len32(&self.color_glyphs),
        ]
    }

    /// Tells the scene the colour the frame's surface is cleared to before it is drawn, for
    /// the quads pushed after this call (see [`Self::push_quad`]). [`Self::clear`] forgets it;
    /// a scene that was never told drops no quad for its colour.
    ///
    /// The caller clears the surface to exactly this colour: the renderer clears to
    /// [`FramePacket::clear`](crate::backend::FramePacket::clear) in
    /// [`Backend::draw`](crate::backend::Backend::draw). A dropped quad leaves that colour
    /// showing.
    pub fn set_clear_color(&mut self, color: Rgba) {
        self.clear_color = Some(color);
    }

    /// Darkens every primitive pushed after this call, as a layer of black of alpha `darken`
    /// laid over them would, until the next call or [`Self::clear`]: when the scene turns a
    /// primitive into its GPU instance ([`Scene::quad_instances`] and the iterators beside it),
    /// the premultiplied linear red, green and blue of each colour are multiplied by
    /// `1 - darken`, and the alpha is left as it is. A colour glyph carries the factor to its
    /// shader. A scene that is never told darkens nothing, and neither does 0.
    ///
    /// The value is taken in steps of 1/255, as an alpha byte is: `round(darken * 255)`, so a
    /// darken of 0.3 is 77 steps, the same black as a quad filled with `Rgba(0, 0, 0, 77)`
    /// would blend. A value below 0 or not a number is 0, and one above 1 is 1. Each primitive
    /// keeps the darken it was pushed under, so one pushed earlier is not changed by a later
    /// call.
    ///
    /// It equals a black quad over the primitives when each pixel it covers is painted by them
    /// from an opaque base; where a translucent edge or shadow lands, the two round at other
    /// points and differ by up to one level for each translucent layer on the pixel. A quad in
    /// the clear colour that [`Self::set_clear_color`] would drop is kept under a darken above
    /// 0, since it no longer is the clear colour on screen.
    ///
    /// Its twin in `framebind-core` is `Visual::darken`, which sets this per element as the
    /// paint walk goes.
    pub fn set_darken(&mut self, darken: f32) {
        self.darken = darken_byte(darken);
    }

    /// Whether `q`, filled with the clear colour (the caller checked), changes no pixel: fully
    /// opaque, with no border that shows and no infinite number in its shape, and with nothing
    /// pushed before it under its clipped extent. Then every pixel it covers already is the
    /// clear colour, and stays so whatever it blends there (antialiased edges, rounded corners
    /// and fractional positions included).
    fn paints_nothing(&self, q: &Quad) -> bool {
        // `push_quad` has dropped a NaN radius or border width already. A quad with an
        // infinite number in its shape is kept: WGSL leaves infinities undefined, and for a
        // -inf radius or an infinite size the shader's maths is NaN, so what it draws there is
        // not the clear colour. (+inf radii and an infinite border width give finite maths and
        // are kept all the same, as the safe side.) The origin is not checked: a non-finite
        // `x` or `y` makes `covered` empty, and `place` drops the quad. A far edge that
        // overflows, as `x + w` for `x` = `w` = 3e38, lies outside every clip (`NO_CLIP` is
        // within ±1e9), so `place` drops that quad too.
        if q.fill.3 != u8::MAX {
            return false;
        }
        let Rect { w, h, .. } = q.bounds;
        let [r0, r1, r2, r3] = q.radii;
        let finite = [w, h, r0, r1, r2, r3, q.border_width]
            .iter()
            .all(|v| v.is_finite());
        let border_hidden = q.border_width == 0.0 || q.border.3 == 0;
        let area = || Bounds::covered(q.bounds).intersect(Bounds::of(self.clip()));
        finite && border_hidden && !area().overlaps(self.painted)
    }

    /// Empties the scene for the next frame, keeping every allocation.
    pub fn clear(&mut self) {
        self.shadows.clear();
        self.glass.clear();
        self.quads.clear();
        self.pictures.clear();
        self.lines.clear();
        self.glyphs.clear();
        self.color_glyphs.clear();
        self.layers.clear();
        self.clips.clear();
        self.drawn = [Bounds::EMPTY; INSTANCE_KINDS];
        self.painted = Bounds::EMPTY;
        self.shadow_run = 0;
        self.clear_color = None;
        self.darken = 0;
        self.content = ContentId::default();
    }

    /// Overwrites everything the scene holds with zeros, then empties it, keeping every
    /// allocation: for a scene that showed what an app wants gone (the screen it left, or the
    /// one before a lock), before it is dropped or kept. Every list (each kind's primitives,
    /// the layers and the clips) is filled with zeroed entries up to its capacity, so the slots
    /// of earlier frames past its length are overwritten too. Afterwards the scene is as a new
    /// one: no clip, no layer, no clear colour, no darken, nothing counted as painted. The clear colour
    /// is forgotten (set to `None`), not overwritten: it is the screen's background colour,
    /// which every frame of the app clears to and which says nothing about what was shown.
    ///
    /// Allocates nothing. The zeros are followed by `zeroize::optimization_barrier`, so the
    /// compiler keeps them even when the scene is dropped right after. Each entry's stored
    /// darken byte is overwritten with the rest. The padding bytes inside an entry (the bytes
    /// after the darken byte, and three more in each colour glyph, two in each picture and
    /// three in each glass surface) are not promised to be overwritten; they never hold a
    /// field's value.
    pub fn wipe(&mut self) {
        #[cfg(test)]
        SCENE_WIPES.with(|w| w.set(w.get() + 1));
        wipe_list(&mut self.shadows, || ZERO_SHADOW);
        wipe_list(&mut self.glass, || ZERO_GLASS);
        wipe_list(&mut self.quads, || ZERO_QUAD);
        wipe_list(&mut self.pictures, || ZERO_PICTURE);
        wipe_list(&mut self.lines, || ZERO_LINE);
        wipe_list(&mut self.glyphs, || ZERO_GLYPH);
        wipe_list(&mut self.color_glyphs, || ZERO_COLOR_GLYPH);
        wipe_list(&mut self.layers, || [0; INSTANCE_KINDS]);
        wipe_list(&mut self.clips, || ZERO_RECT);
        self.clear();
        // The extents tell where text was; `clear` set them empty.
        zeroize::optimization_barrier(&self.drawn);
        zeroize::optimization_barrier(&self.painted);
    }

    #[cfg(test)]
    pub(crate) fn capacities(&self) -> [usize; 9] {
        [
            self.shadows.capacity(),
            self.glass.capacity(),
            self.quads.capacity(),
            self.pictures.capacity(),
            self.lines.capacity(),
            self.glyphs.capacity(),
            self.color_glyphs.capacity(),
            self.layers.capacity(),
            self.clips.capacity(),
        ]
    }

    /// Whether nothing was pushed (or kept) since the scene was made or cleared.
    pub fn is_empty(&self) -> bool {
        self.ends() == [0; INSTANCE_KINDS]
    }

    /// The scene's batches in draw order: per layer, one batch per kind that has instances.
    /// Allocates a new `Vec`; the renderer uses [`Scene::batches_into`].
    pub fn batches(&self) -> Vec<Batch> {
        let mut out = Vec::new();
        self.batches_into(&mut out);
        out
    }

    /// The scene's batches, written into `out` (emptied first). The renderer passes the same
    /// `Vec` every frame, so a steady frame allocates nothing for its batches.
    pub fn batches_into(&self, out: &mut Vec<Batch>) {
        out.clear();
        self.for_each_batch(|batch| out.push(batch));
    }

    /// Calls `f` with each of the scene's batches in draw order, as [`Scene::batches`] lists
    /// them, without allocating.
    pub(crate) fn for_each_batch(&self, mut f: impl FnMut(Batch)) {
        self.for_each_layer_batch(|_, batch| f(batch));
    }

    /// [`Scene::for_each_batch`], with the index of the layer each batch is in (0 for the first
    /// layer; a layer with no instance has an index and no batch).
    pub(crate) fn for_each_layer_batch(&self, mut f: impl FnMut(usize, Batch)) {
        let kinds = [
            Kind::Shadow,
            Kind::Glass,
            Kind::Quad,
            Kind::Picture,
            Kind::Line,
            Kind::Glyph,
            Kind::ColorGlyph,
        ];
        let mut start = [0; INSTANCE_KINDS];
        for (layer, end) in self.layers.iter().copied().chain([self.ends()]).enumerate() {
            for kind in kinds {
                let k = kind_index(kind);
                let range = start[k]..end[k];
                if !range.is_empty() {
                    f(layer, Batch { kind, range });
                }
            }
            start = end;
        }
    }
}

const ZERO_RECT: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 0.0,
    h: 0.0,
};
const ZERO_RGBA: Rgba = Rgba(0, 0, 0, 0);
const ZERO_SHADOW: Clipped<Shadow> = Clipped {
    item: Shadow {
        bounds: ZERO_RECT,
        radius: 0.0,
        blur: 0.0,
        color: ZERO_RGBA,
    },
    clip: ZERO_RECT,
    darken: 0,
};
const ZERO_GLASS: Clipped<Glass> = Clipped {
    item: Glass {
        bounds: ZERO_RECT,
        radii: [0.0; 4],
        fallback: ZERO_RGBA,
        border_width: 0.0,
        border: ZERO_RGBA,
        blur_px: 0.0,
        sharp_px: 0.0,
        tone: [0.0; 4],
        mix: [0.0; 2],
        lens: GlassLens {
            band_px: 0.0,
            curve_px: 0.0,
            blur_share: 0.0,
        },
        rim: GlassRim {
            line: [0.0; 2],
            glow: [0.0; 2],
            line_px: 0.0,
            glow_px: 0.0,
            side_power: 0.0,
            floor: 0.0,
        },
        fallback_only: false,
        opacity: 1.0,
    },
    clip: ZERO_RECT,
    darken: 0,
};
const ZERO_QUAD: Clipped<Quad> = Clipped {
    item: Quad {
        bounds: ZERO_RECT,
        radii: [0.0; 4],
        fill: ZERO_RGBA,
        border_width: 0.0,
        border: ZERO_RGBA,
    },
    clip: ZERO_RECT,
    darken: 0,
};
const ZERO_PICTURE: Clipped<Picture> = Clipped {
    item: Picture {
        bounds: ZERO_RECT,
        uv: ZERO_RECT,
        radii: [0.0; 4],
        opacity: 0,
        texture: TextureSlot::new(0),
        generation: 0,
        opaque: false,
        secret: false,
    },
    clip: ZERO_RECT,
    darken: 0,
};
const ZERO_LINE: Clipped<Line> = Clipped {
    item: Line {
        from: [0.0; 2],
        to: [0.0; 2],
        width: 0.0,
        color: ZERO_RGBA,
    },
    clip: ZERO_RECT,
    darken: 0,
};
const ZERO_GLYPH: Clipped<Glyph> = Clipped {
    item: Glyph {
        bounds: ZERO_RECT,
        uv: ZERO_RECT,
        color: ZERO_RGBA,
    },
    clip: ZERO_RECT,
    darken: 0,
};
const ZERO_COLOR_GLYPH: Clipped<ColorGlyph> = Clipped {
    item: ColorGlyph {
        bounds: ZERO_RECT,
        uv: ZERO_RECT,
        opacity: 0,
    },
    clip: ZERO_RECT,
    darken: 0,
};

/// Fills `list` with `zero()` up to its capacity, over every slot an earlier frame wrote, and
/// leaves it full. Allocates nothing: the length never passes the capacity.
fn wipe_list<T>(list: &mut Vec<T>, zero: impl FnMut() -> T) {
    list.clear();
    list.resize_with(list.capacity(), zero);
    // Keeps the writes from being removed as dead stores before the scene is dropped.
    zeroize::optimization_barrier(list.as_slice());
}

#[cfg(test)]
thread_local! {
    /// How many times [`Scene::wipe`] ran on this thread, for tests that check a scene was
    /// wiped before it went.
    static SCENE_WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times [`Scene::wipe`] has run on this thread.
#[cfg(test)]
pub(crate) fn wipes_on_this_thread() -> usize {
    SCENE_WIPES.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
