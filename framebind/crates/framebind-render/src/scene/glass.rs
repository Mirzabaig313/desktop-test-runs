//! The glass primitive: a rounded rectangle that shows what was drawn before it, blurred,
//! saturated, lifted and tinted, with a lens band and a rim at its edge; and the rule that
//! places it in a layer by its reach.
//!
//! The scene stores the surface. A backend that runs the glass pass (Metal, with the crate's `glass`
//! feature) draws it as glass; every other one draws its fallback quad
//! ([`glass_fallback_of`](crate::instances::glass_fallback_of)) in its place.

use super::{Bounds, Clipped, INSTANCE_KINDS, Kind, Scene, kind_index, line_half_width};
use super::{LINE_FEATHER_PAD, shadow_extent};
use crate::color::Rgba;
use crate::geometry::Rect;
use crate::glass::{LENS_BEND, LevelPlan, level_plan, reach_px};

/// The most a glass surface saturates the colours behind it: a [`Glass::saturation`] above it
/// is this, one below 0 is 0.
pub const MAX_GLASS_SATURATION: f32 = 4.0;

/// The most a glass surface's contrast or brightness lift is ([`GlassLift`]): a value above it
/// is this, one below 0 is 0.
pub const MAX_GLASS_LIFT: f32 = 2.0;

/// The widest band at a glass surface's edge, in px: the lens ([`Glass::lens_px`]), the border
/// ([`Glass::border_width`]), the rim highlight ([`Glass::highlight_width_px`]), the specular line
/// and the glow ([`GlassBand::width_px`]). A wider one is this, a negative one 0.
pub const MAX_GLASS_BAND_PX: f32 = 256.0;

/// The largest blur a glass surface asks for, in px ([`Glass::blur_px`]): a larger one is this,
/// a negative one 0. It lies past the deepest level plan's sigma, so every blur at or above that
/// sigma draws the deepest plan.
pub const MAX_GLASS_BLUR_PX: f32 = 256.0;

/// The contrast and brightness a glass surface applies to its blurred backdrop: 1.0 and 1.0
/// leave it as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassLift {
    /// The contrast around mid-grey: below 1 pulls the backdrop toward grey.
    pub contrast: f32,
    /// The brightness factor: above 1 lightens the backdrop.
    pub brightness: f32,
}

/// One stop of a glass surface's rim highlight, along the axis from the top left to the bottom
/// right corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassStop {
    /// Where the stop sits along the axis, 0.0 at the top left to 1.0 at the bottom right.
    pub position: f32,
    /// The white's alpha at the stop, 0.0 to 1.0.
    pub alpha: f32,
}

/// A band of white inside a glass surface's edge: the specular line or the glow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlassBand {
    /// How far the band reaches in from the edge, in px.
    pub width_px: f32,
    /// The white's alpha at the edge, 0.0 to 1.0.
    pub alpha: f32,
}

/// A glass surface: what was drawn before it under `bounds`, blurred by `blur_px`, saturated,
/// lifted and mixed with `tint`, bent in a band `lens_px` wide at the edge, with the rim
/// highlight, the specular line, the glow and the border on top. Everything is in physical
/// pixels; colours are straight sRGB, as [`Rgba`] always is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    /// The rectangle.
    pub bounds: Rect,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// The tint mixed over the processed backdrop.
    pub tint: Rgba,
    /// The opaque fill drawn in place of the glass where the pass does not run.
    pub fallback: Rgba,
    /// How far the border reaches in from the edge; 0 draws none.
    pub border_width: f32,
    /// The border's colour.
    pub border: Rgba,
    /// The sigma of the Gaussian the blur stands for, in px. The blur runs at half size, from
    /// the level plan of half this sigma.
    pub blur_px: f32,
    /// How far in from the edge the lens bends the backdrop, in px: the rim shows what lies further
    /// in, mirrored. At most a quarter of the shorter side bends.
    pub lens_px: f32,
    /// The saturation of the blurred backdrop: 1.0 leaves it, 0.0 is grey.
    pub saturation: f32,
    /// The contrast and brightness of the blurred backdrop.
    pub lift: GlassLift,
    /// The rim highlight's five stops, in order of their positions.
    pub highlight: [GlassStop; 5],
    /// How far the rim highlight reaches in from the edge, in px; 0 draws none.
    pub highlight_width_px: f32,
    /// The bright line inside the top and left edges.
    pub specular: GlassBand,
    /// The brighter band near the edge.
    pub glow: GlassBand,
    /// Draw the fallback fill only, with no backdrop: for a surface over something that must
    /// not show through it.
    pub fallback_only: bool,
    /// How much of the finished glass is drawn over what lies under it: 1.0 the whole, 0.0 nothing.
    /// The blur, the tint and the light fade as one, and the sharp content shows through by the
    /// rest. The fallback fades by it too.
    pub opacity: f32,
}

/// `v` within `0.0..=max`; infinities go to the nearer end. The caller has dropped NaN.
fn within(v: f32, max: f32) -> f32 {
    v.clamp(0.0, max)
}

/// `g` with every number brought within its bound, or `None` when it draws nothing: a NaN
/// anywhere, a value of its bounds or radii that is not finite, or an opacity of 0.
fn checked(g: Glass) -> Option<Glass> {
    let shape = [g.bounds.x, g.bounds.y, g.bounds.w, g.bounds.h];
    if !shape.iter().chain(&g.radii).all(|v| v.is_finite()) {
        return None;
    }
    let stops = g.highlight.iter().flat_map(|s| [s.position, s.alpha]);
    let rest = [
        g.border_width,
        g.highlight_width_px,
        g.blur_px,
        g.lens_px,
        g.saturation,
        g.lift.contrast,
        g.lift.brightness,
        g.specular.width_px,
        g.specular.alpha,
        g.glow.width_px,
        g.glow.alpha,
        g.opacity,
    ];
    if rest.into_iter().chain(stops).any(f32::is_nan) || g.opacity <= 0.0 {
        return None;
    }
    let band = |b: GlassBand| GlassBand {
        width_px: within(b.width_px, MAX_GLASS_BAND_PX),
        alpha: within(b.alpha, 1.0),
    };
    Some(Glass {
        border_width: within(g.border_width, MAX_GLASS_BAND_PX),
        highlight_width_px: within(g.highlight_width_px, MAX_GLASS_BAND_PX),
        blur_px: within(g.blur_px, MAX_GLASS_BLUR_PX),
        lens_px: within(g.lens_px, MAX_GLASS_BAND_PX),
        saturation: within(g.saturation, MAX_GLASS_SATURATION),
        lift: GlassLift {
            contrast: within(g.lift.contrast, MAX_GLASS_LIFT),
            brightness: within(g.lift.brightness, MAX_GLASS_LIFT),
        },
        highlight: g.highlight.map(|s| GlassStop {
            position: within(s.position, 1.0),
            alpha: within(s.alpha, 1.0),
        }),
        specular: band(g.specular),
        glow: band(g.glow),
        opacity: within(g.opacity, 1.0),
        ..g
    })
}

/// The level plan of `g`'s blur: the plan of half its sigma, as the blur runs at half size.
pub(crate) fn glass_plan(g: &Glass) -> LevelPlan {
    level_plan(g.blur_px / 2.0)
}

/// How far in from the edge the lens of `g` bends the backdrop, in px: [`Glass::lens_px`], held to
/// a quarter of the shorter side. The sample moves inward by at most [`LENS_BEND`] times this, so
/// it never passes the middle of the surface, where the bends of two opposite edges would meet in a
/// seam. The instance carries this number and the reach reads it.
pub(crate) fn glass_lens_px(g: &Glass) -> f32 {
    let shorter = g.bounds.w.abs().min(g.bounds.h.abs());
    g.lens_px.min(shorter / 2.0 / LENS_BEND)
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

/// Where anything drawn can reach a pixel `c` draws. A pixel reads the blurred backdrop up to the
/// lens's bend away, inward, so inside the bounds: the visible part grown by the bend and cut to
/// the bounds holds every place read. That part grown by the level plan's reach (the half-size
/// read, the blur and the composite's read) holds what those places show. Where a clip cuts the
/// surface near its rim, the rim still reads under the part the clip hides, so content there
/// counts. A glass that draws its fallback only reads no backdrop: its visible part.
pub(crate) fn glass_reach(c: &Clipped<Glass>) -> Bounds {
    let visible = glass_visible(c);
    if c.item.fallback_only {
        return visible;
    }
    let read = grown(visible, LENS_BEND * glass_lens_px(&c.item));
    let read = read.intersect(Bounds::covered(c.item.bounds));
    grown(read, reach_px(glass_plan(&c.item)))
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
    /// starts one and nothing of a later kind in the current layer meets the layer's last shadow
    /// (its own shadow, pushed just before it, as a rule), the new layer starts at that shadow,
    /// which then draws under it and out of its backdrop too: the shadow overlaps nothing it moves
    /// past, so no pixel changes. It is placed with its reach: the part of it that its visible
    /// pixels read through the lens, grown by the blur's reach. A shadow pushed later that meets
    /// the reach starts a new layer, as one that meets a later kind's extent does.
    ///
    /// It is dropped, drawing nothing and starting no layer, when a value of its bounds or radii
    /// is not finite, when any of its numbers is NaN, when its opacity is 0 or less, or when it lies
    /// wholly outside the clip or has no area. A negative blur, lens or band width is 0. The blur is
    /// at most [`MAX_GLASS_BLUR_PX`], each band width at most [`MAX_GLASS_BAND_PX`], the saturation
    /// within `0..=`[`MAX_GLASS_SATURATION`], each lift within `0..=`[`MAX_GLASS_LIFT`], and every
    /// alpha, stop position and opacity within `0..=1`.
    ///
    /// Metal draws it as glass in a build with the crate's `glass` feature. Vulkan, Metal without the
    /// feature, and Metal for a surface past one of the pass's bounds draw it as a quad of its
    /// [`Glass::fallback`] fill and its border, both faded by [`Glass::opacity`], in the surface's
    /// place in the draw order.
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
            let own_shadow = self.last_shadow_uncovered();
            self.new_layer();
            if own_shadow && let Some(starts) = self.layers.last_mut() {
                // The new layer starts at it: it draws under the glass, out of its backdrop.
                starts[kind_index(Kind::Shadow)] -= 1;
            }
        }
        self.drawn[k] = self.drawn[k].union(glass_reach(c));
        self.painted = self.painted.union(glass_visible(c));
    }

    /// Whether the current layer's last shadow has nothing of a later kind of the layer over
    /// it: then it may draw after the rest of the layer with no pixel changed. A surface's own
    /// shadow, pushed just before it, always has nothing over it.
    fn last_shadow_uncovered(&self) -> bool {
        let s = kind_index(Kind::Shadow);
        let start = self.layers.last().map_or(0, |starts| starts[s]) as usize;
        let Some(last) = self.shadows.last() else {
            return false;
        };
        if self.shadows.len() <= start {
            return false;
        }
        let extent = drawn_extent(last, shadow_extent(&last.item));
        !self.drawn[s + 1..]
            .iter()
            .any(|later| later.overlaps(extent))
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
    /// draws. Earlier glass counts, drawn as its fallback; pictures, which no backend draws, do
    /// not. It allocates nothing.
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
