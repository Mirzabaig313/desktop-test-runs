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

/// A filled, rounded rectangle with an optional border inside its edge, in physical pixels. Edges
/// are antialiased over 1 px.
pub struct Quad {
    /// The rectangle.
    pub bounds: Rect,
    /// Top-left, top-right, bottom-right, bottom-left. Each is limited to half the shorter side.
    pub radii: [f32; 4],
    /// The fill, inside the border.
    pub fill: Rgba,
    /// How far the border reaches in from the edge. 0 draws none.
    pub border_width: f32,
    /// The border's colour.
    pub border: Rgba,
}

/// A drop shadow: a rounded rectangle blurred by a Gaussian, in physical pixels.
pub struct Shadow {
    /// The rectangle before the blur, which reaches up to [`shadow_spread`]`(blur)` past it.
    pub bounds: Rect,
    /// The radius of every corner. Limited to half the shorter side.
    pub radius: f32,
    /// The Gaussian's sigma. 0 draws a hard edge.
    pub blur: f32,
    /// The colour at full coverage.
    pub color: Rgba,
}

/// How far a shadow reaches past its bounds: 3 sigma, in the unit of `blur`. A negative blur counts
/// as 0.
pub fn shadow_spread(blur: f32) -> f32 {
    3.0 * blur.max(0.0)
}

/// The coverage `shadow.wgsl` leaves beyond `k` sigma. Uses the shader's own `erf` approximation.
fn shadow_tail(k: f32) -> f32 {
    let a = k * std::f32::consts::FRAC_1_SQRT_2;
    let poly = 1.0 + (0.278393 + (0.230389 + (0.000972 + 0.078108 * a) * a) * a) * a;
    0.5 / (poly * poly * poly * poly)
}

/// The smallest alpha times coverage that can change an 8-bit pixel: half a level.
const MIN_VISIBLE_ALPHA: f32 = 1.0 / 512.0;

/// Extra reach of a capped shadow, since its clip is snapped to whole pixels.
const SHADOW_CAP_MARGIN_PX: f32 = 1.0;

/// How far past its bounds a shadow draws anything visible, in px. It ends where the tail's
/// coverage times `alpha` falls under [`MIN_VISIBLE_ALPHA`], and never past [`shadow_spread`].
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

/// The bounds of `s` grown by [`shadow_spread`].
pub(crate) fn shadow_extent(s: &Shadow) -> Rect {
    grow(s.bounds, shadow_spread(s.blur))
}

fn grow(r: Rect, by: f32) -> Rect {
    Rect {
        x: r.x - by,
        y: r.y - by,
        w: r.w + 2.0 * by,
        h: r.h + 2.0 * by,
    }
}

/// A glyph or icon from the grey atlas, tinted with one colour.
pub struct Glyph {
    /// Where it is drawn, in physical pixels.
    pub bounds: Rect,
    /// The source rectangle in atlas texels.
    pub uv: Rect,
    /// The text colour. The atlas's coverage scales its alpha.
    pub color: Rgba,
}

/// A glyph with its own colours (an emoji), from the colour atlas.
pub struct ColorGlyph {
    /// Where it is drawn, in physical pixels.
    pub bounds: Rect,
    /// The source rectangle in atlas texels.
    pub uv: Rect,
    /// 0 is transparent, 255 opaque.
    pub opacity: u8,
}

/// A straight segment with round caps, in physical pixels, antialiased over 1 px.
///
/// A segment of zero length is a dot. A line thinner than 1 px is drawn 1 px wide and fainter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// One end, `[x, y]`.
    pub from: [f32; 2],
    /// The other end, `[x, y]`.
    pub to: [f32; 2],
    /// The stroke's width, at most [`MAX_LINE_WIDTH_PX`].
    pub width: f32,
    /// The stroke's colour.
    pub color: Rgba,
}

/// The widest line, in physical pixels. [`Scene::push_line`] narrows a wider one.
pub const MAX_LINE_WIDTH_PX: f32 = 4096.0;

/// How far a line's quad reaches past the half-width, in px. The feather needs half a pixel.
/// `line.wgsl` uses the same value.
pub(crate) const LINE_FEATHER_PAD: f32 = 1.0;

/// Lines are cut to `-LINE_SPACE..LINE_SPACE`, clip or no clip. That is larger than any
/// framebuffer, and an `f32` still resolves 1/128 px there.
pub(crate) const LINE_SPACE: f32 = 65536.0;

/// Half the width a line is drawn with, at least half a pixel. Thinner strokes would shimmer as
/// they move across pixel centres.
pub(crate) fn line_half_width(width: f32) -> f32 {
    width.max(1.0) * 0.5
}

/// Fades a line that is drawn wider than it is (see [`line_half_width`]).
pub(crate) fn line_alpha_scale(width: f32) -> f32 {
    width.min(1.0)
}

/// The box of a line with its feather.
fn line_box(l: &Line) -> Rect {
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

/// The kinds of primitives, in the order a layer draws them.
///
/// Glass comes before quads because its content sits on it, and after shadows because its own
/// shadow lies under it. Colour glyphs are apart from grey ones because they use another pipeline.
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
    /// [`Glyph`]s of the grey atlas.
    Glyph,
    /// [`ColorGlyph`]s of the colour atlas.
    ColorGlyph,
}

impl Kind {
    /// This kind's place in the arrays of [`Scene::instance_counts`] and
    /// [`Scene::instance_capacities`]. A new kind can shift the places after it.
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

/// The number of [`Kind`]s.
pub const INSTANCE_KINDS: usize = 7;

/// Consecutive instances of one kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    /// The kind of the instances.
    pub kind: Kind,
    /// Their indices in that kind's array of [`crate::testing::InstanceData`].
    pub range: Range<u32>,
}

/// The clip when none is pushed: larger than any surface, so the shaders need no special case.
pub const NO_CLIP: Rect = Rect {
    x: -1e9,
    y: -1e9,
    w: 2e9,
    h: 2e9,
};

/// A primitive with the clip and the darken it was pushed under.
pub(crate) struct Clipped<T> {
    pub item: T,
    pub clip: Rect,
    /// In steps of 1/255.
    pub darken: u8,
}

/// The edges of a rectangle. Empty when `x0 >= x1` or `y0 >= y1`, or when an edge is NaN.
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

    /// The edges of `r`. A negative size makes it empty.
    pub(crate) fn of(r: Rect) -> Self {
        Self {
            x0: r.x,
            y0: r.y,
            x1: r.x + r.w,
            y1: r.y + r.h,
        }
    }

    /// The area a primitive covers. A negative size is rasterised leftwards or upwards, so the
    /// edges are ordered.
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

    fn grown(self, by: f32) -> Self {
        Self {
            x0: self.x0 - by,
            y0: self.y0 - by,
            x1: self.x1 + by,
            y1: self.y1 + by,
        }
    }
}

impl Default for Bounds {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// The part both rectangles share, with a size of zero when there is none.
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

/// How far outside an edge a computed crossing still counts, in px. Without it, rounding could make
/// a line through a corner miss both edges.
const CROSSING_SLACK: f64 = 1e-6;

/// Moves `v` onto `lo..=hi` when it is at most [`CROSSING_SLACK`] outside. `None` for NaN.
fn onto_edge(v: f64, lo: f64, hi: f64) -> Option<f64> {
    (v >= lo - CROSSING_SLACK && v <= hi + CROSSING_SLACK).then(|| v.max(lo).min(hi))
}

/// The part of the segment `from`..`to` inside `b`, or `None`. An endpoint inside `b` is returned
/// bit for bit.
///
/// Endpoints can be as far away as `f32::MAX`, where interpolating between them would cancel. So a
/// cut end takes the coordinate of the box edge exactly. The other coordinate comes from the inside
/// end when there is one, and from the line equation `a x + b y + c = 0` when both ends are
/// outside. The products in `c` are exact in `f64`.
fn cut_segment(from: [f32; 2], to: [f32; 2], b: Bounds) -> Option<([f32; 2], [f32; 2])> {
    let inside = |p: [f32; 2]| p[0] >= b.x0 && p[0] <= b.x1 && p[1] >= b.y0 && p[1] <= b.y1;
    match (inside(from), inside(to)) {
        (true, true) => return Some((from, to)),
        (true, false) => return Some((from, leave_box(from, to, b))),
        (false, true) => return Some((leave_box(to, from, b), to)),
        (false, false) => {}
    }
    // Both ends lie beyond the same edge.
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
    // The position along the segment, growing from `from` to `to`.
    let along = |x: f64, y: f64| x * lb - y * la;
    // The first and last crossing of the infinite line with the box.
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
            // Keeps the y of a horizontal line exact.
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
    let ((s_entry, entry), (s_exit, exit)) = (entry?, exit?);
    // The segment ends before the box or begins after it.
    if along(x0, y0) > s_exit || along(x1, y1) < s_entry {
        return None;
    }
    let to_f32 = |p: [f64; 2]| p.map(|v| v as f32);
    Some((to_f32(entry), to_f32(exit)))
}

/// Where the segment from `inside` to `outside` leaves `b`: Liang-Barsky from the inside end, where
/// every term is about the size of the box.
fn leave_box(inside: [f32; 2], outside: [f32; 2], b: Bounds) -> [f32; 2] {
    let p = inside.map(f64::from);
    let d = [f64::from(outside[0]) - p[0], f64::from(outside[1]) - p[1]];
    let lo = [f64::from(b.x0), f64::from(b.y0)];
    let hi = [f64::from(b.x1), f64::from(b.y1)];
    // `(t, axis, edge)` of the first edge met.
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
    // Not reached: `outside` differs from `inside`, so some axis moves.
    let Some((t, axis, edge)) = first else {
        return inside;
    };
    let other = 1 - axis;
    let mut q = [0.0; 2];
    q[axis] = edge;
    // The clamp only absorbs rounding.
    q[other] = (p[other] + t * d[other]).max(lo[other]).min(hi[other]);
    q.map(|v| v as f32)
}

fn holds_nan(values: &[f32]) -> bool {
    values.iter().any(|v| v.is_nan())
}

/// See [`Kind::index`].
pub(crate) fn kind_index(kind: Kind) -> usize {
    kind.index()
}

/// The display list of one frame, in physical pixels.
///
/// Layers draw in order. Within a layer the kinds draw in [`Kind`]'s order. A primitive joins the
/// current layer unless it would then draw under something it overlaps, in which case it starts a
/// new one. Painter's order is kept, and a long list of cards still takes a few batches.
///
/// Clips are rectangles with hard edges. A rounded container clips its children to its bounding
/// box.
///
/// These are dropped on push: anything wholly outside the clip, a quad or shadow with a NaN in its
/// shape, and, once [`Scene::set_clear_color`] was called, an opaque quad in the clear colour with
/// nothing under it.
///
/// A [`Glass`] surface samples what the layers before its own drew. [`Scene::push_glass`] says how
/// it is placed.
#[derive(Default)]
pub struct Scene {
    pub(crate) shadows: Vec<Clipped<Shadow>>,
    /// Checked and clamped by [`Scene::push_glass`].
    pub(crate) glass: Vec<Clipped<Glass>>,
    pub(crate) quads: Vec<Clipped<Quad>>,
    /// Checked by [`Scene::push_picture`].
    pub(crate) pictures: Vec<Clipped<Picture>>,
    /// Checked and clamped by [`Scene::push_line`].
    pub(crate) lines: Vec<Clipped<Line>>,
    pub(crate) glyphs: Vec<Clipped<Glyph>>,
    pub(crate) color_glyphs: Vec<Clipped<ColorGlyph>>,
    /// For each layer after the first, where it starts in each kind's list.
    layers: Vec<[u32; INSTANCE_KINDS]>,
    /// Each entry is already intersected with the ones below it.
    clips: Vec<Rect>,
    /// The union of the clipped extents in the current layer, per kind.
    drawn: [Bounds; INSTANCE_KINDS],
    /// The union of the clipped extents of everything pushed since the last [`Scene::clear`].
    painted: Bounds,
    /// The shadows pushed since the last primitive of another kind.
    shadow_run: usize,
    clear_color: Option<Rgba>,
    /// Given to the next primitive, in steps of 1/255.
    darken: u8,
    content: ContentId,
}

/// Changes with each [`Scene::clear`], so a [`SceneMark`] of older content is recognised.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ContentId(u64);

impl Default for ContentId {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        ContentId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// Where a scene stood when [`Scene::mark`] was called.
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

/// Prints no field: extents and counts tell where text was and how much.
impl std::fmt::Debug for SceneMark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneMark").finish_non_exhaustive()
    }
}

/// `darken` in steps of 1/255, rounded like an alpha byte. NaN gives 0.
fn darken_byte(darken: f32) -> u8 {
    if darken.is_nan() {
        return 0;
    }
    (darken.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The factor for linear premultiplied colours, as black of alpha `byte` over them would give.
pub(crate) fn darken_factor(byte: u8) -> f32 {
    1.0 - f32::from(byte) / 255.0
}

fn len32<T>(v: &[T]) -> u32 {
    u32::try_from(v.len()).expect("scene exceeds u32::MAX instances")
}

impl Scene {
    /// Adds a quad under the current clip.
    ///
    /// Drops one that lies wholly outside the clip, has no area, or has a NaN radius or border
    /// width. Also drops one that changes no pixel: opaque, exactly the clear colour, without a
    /// visible border, and with nothing under it. A dropped quad starts no layer.
    pub fn push_quad(&mut self, q: Quad) {
        if holds_nan(&q.radii) || q.border_width.is_nan() {
            return;
        }
        // A darkened quad no longer has the clear colour on screen, so it is kept.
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

    /// Adds a shadow under the current clip.
    ///
    /// Drops one that lies wholly outside the clip, has no area, or has a NaN blur or radius. A
    /// negative blur counts as 0. The faint end of the blur, which cannot change a pixel, is cut
    /// off.
    pub fn push_shadow(&mut self, s: Shadow) {
        let reach = shadow_reach(s.blur, s.color.3);
        self.push_shadow_reaching(s, reach);
    }

    /// [`Scene::push_shadow`] with the reach past the bounds given, in px.
    pub(crate) fn push_shadow_reaching(&mut self, s: Shadow, reach: f32) {
        if holds_nan(&[s.blur, s.radius]) {
            return;
        }
        let drawn = grow(s.bounds, reach);
        if let Some(clip) = self.place(Kind::Shadow, drawn) {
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

    /// Adds a line under the current clip.
    ///
    /// Drops one with a non-finite endpoint or width, a width of 0 or less, or a transparent
    /// colour. The width is limited to [`MAX_LINE_WIDTH_PX`]. The segment is cut to the clip, grown
    /// so that no pixel inside the clip changes. This keeps the endpoints where an `f32` is
    /// precise.
    pub fn push_line(&mut self, l: Line) {
        let finite = l.from.iter().chain(&l.to).all(|v| v.is_finite()) && l.width.is_finite();
        if !finite || l.width <= 0.0 || l.color.3 == 0 {
            return;
        }
        let width = l.width.min(MAX_LINE_WIDTH_PX);
        let reach = line_half_width(width) + LINE_FEATHER_PAD;
        let space = Rect {
            x: -LINE_SPACE,
            y: -LINE_SPACE,
            w: 2.0 * LINE_SPACE,
            h: 2.0 * LINE_SPACE,
        };
        let grown = Bounds::of(intersect(self.clip(), space)).grown(reach);
        let Some((from, to)) = cut_segment(l.from, l.to, grown) else {
            return;
        };
        let l = Line {
            from,
            to,
            width,
            ..l
        };
        if let Some(clip) = self.place(Kind::Line, line_box(&l)) {
            self.lines.push(Clipped {
                item: l,
                clip,
                darken: self.darken,
            });
        }
    }

    /// Adds a grey glyph under the current clip. Drops one that lies wholly outside the clip or has
    /// no area.
    ///
    /// When `bounds` and `uv` have the same size, the atlas is read by nearest texel. Such a glyph
    /// must start on a whole pixel, or the texel read can be the neighbour. Any other glyph is read
    /// with a linear filter, which reads one texel past `uv`: the atlas must leave that texel
    /// empty.
    pub fn push_glyph(&mut self, g: Glyph) {
        if let Some(clip) = self.place(Kind::Glyph, g.bounds) {
            self.glyphs.push(Clipped {
                item: g,
                clip,
                darken: self.darken,
            });
        }
    }

    /// Adds a colour glyph under the current clip, by the rules of [`Self::push_glyph`].
    pub fn push_color_glyph(&mut self, g: ColorGlyph) {
        if let Some(clip) = self.place(Kind::ColorGlyph, g.bounds) {
            self.color_glyphs.push(Clipped {
                item: g,
                clip,
                darken: self.darken,
            });
        }
    }

    /// Clips everything pushed until the matching [`Self::pop_clip`] to `rect` and the current
    /// clip.
    pub fn push_clip(&mut self, rect: Rect) {
        let clip = intersect(self.clip(), rect);
        self.clips.push(clip);
    }

    /// Undoes the last [`Self::push_clip`]. Does nothing when no clip is pushed.
    pub fn pop_clip(&mut self) {
        self.clips.pop();
    }

    /// The clip the next primitive gets: [`NO_CLIP`] when none is pushed.
    pub fn clip(&self) -> Rect {
        self.clips.last().copied().unwrap_or(NO_CLIP)
    }

    /// Decides the layer of a primitive that covers `extent`, records the extent and returns its
    /// clip. `None` when nothing of it is visible.
    ///
    /// Only the union of each kind's extents is kept, so a layer may be split without need.
    /// Overlapping primitives are never reordered.
    fn place(&mut self, kind: Kind, extent: Rect) -> Option<Rect> {
        let clip = self.clip();
        let covered = Bounds::covered(extent);
        // Before intersecting: `f32::max` and `min` would replace a NaN edge with the clip's.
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
            // The shadows pushed just before may belong to the same surface as this one.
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

    /// Notes where the scene stands, for [`Self::rewind`].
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

    /// Takes back every primitive and layer added since `mark`. The clip, the darken and the clear
    /// colour stay, so the caller pops the clips it pushed. The bytes stay in the lists' spare
    /// capacity until [`Self::wipe`].
    ///
    /// A mark of another scene, or of content that is gone, changes nothing.
    ///
    /// # Panics
    ///
    /// In a debug build, for such a mark.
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

    /// Whether the scene still holds everything it held when it gave `mark`.
    fn holds(&self, mark: &SceneMark) -> bool {
        let is_longer = |(now, then): (&u32, &u32)| now >= then;
        mark.content == self.content
            && self.ends().iter().zip(&mark.ends).all(is_longer)
            && self.layers.len() >= mark.layers
    }

    /// The length of each kind's list.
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

    /// Sets the colour the surface is cleared to, for the quads pushed after this call (see
    /// [`Self::push_quad`]). [`Self::clear`] forgets it.
    ///
    /// It must be the [`FramePacket::clear`](crate::backend::FramePacket::clear) of the frame,
    /// since a dropped quad leaves that colour showing.
    pub fn set_clear_color(&mut self, color: Rgba) {
        self.clear_color = Some(color);
    }

    /// Darkens every primitive pushed after this call, like a layer of black with alpha `darken`
    /// over it. Lasts until the next call or [`Self::clear`].
    ///
    /// `darken` is limited to `0.0..=1.0` and rounded to steps of 1/255. NaN is 0. The
    /// premultiplied linear colour is multiplied by `1 - darken`, and the alpha stays. Where
    /// translucent primitives overlap, the result can differ from a real black quad by one level
    /// per primitive.
    pub fn set_darken(&mut self, darken: f32) {
        self.darken = darken_byte(darken);
    }

    /// Whether `q`, which has the clear colour, changes no pixel. True when it is opaque, has no
    /// visible border and has nothing under it. Its antialiased edges blend the clear colour with
    /// itself.
    fn paints_nothing(&self, q: &Quad) -> bool {
        // WGSL leaves infinities undefined, so a quad with one in its shape may draw another
        // colour. An infinite origin needs no check: `place` drops that quad.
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

    /// Empties the scene for the next frame and keeps its allocations.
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

    /// Overwrites everything the scene holds with zeros, then empties it. For content that must not
    /// stay in memory, such as the screen before a lock.
    ///
    /// Spare capacity is overwritten too, and the allocations are kept. Padding bytes inside an
    /// entry may stay, but they never hold a field's value.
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
        // The extents tell where text was. `clear` has reset them.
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

    /// Whether the scene holds no primitive.
    pub fn is_empty(&self) -> bool {
        self.ends() == [0; INSTANCE_KINDS]
    }

    /// The batches in draw order, in a new `Vec`. See [`Scene::batches_into`].
    pub fn batches(&self) -> Vec<Batch> {
        let mut out = Vec::new();
        self.batches_into(&mut out);
        out
    }

    /// Writes the batches in draw order into `out`, which is emptied first.
    pub fn batches_into(&self, out: &mut Vec<Batch>) {
        out.clear();
        self.for_each_batch(|batch| out.push(batch));
    }

    /// Calls `f` with each batch in draw order.
    pub(crate) fn for_each_batch(&self, mut f: impl FnMut(Batch)) {
        self.for_each_layer_batch(|_, batch| f(batch));
    }

    /// [`Scene::for_each_batch`] with the index of the batch's layer.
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

/// Fills `list` with zeros up to its capacity, without allocating.
fn wipe_list<T>(list: &mut Vec<T>, zero: impl FnMut() -> T) {
    list.clear();
    list.resize_with(list.capacity(), zero);
    // Keeps the writes from being removed as dead stores.
    zeroize::optimization_barrier(list.as_slice());
}

#[cfg(test)]
thread_local! {
    /// For tests that a scene was wiped.
    static SCENE_WIPES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times [`Scene::wipe`] has run on this thread.
#[cfg(test)]
pub(crate) fn wipes_on_this_thread() -> usize {
    SCENE_WIPES.with(std::cell::Cell::get)
}

#[cfg(test)]
mod tests;
