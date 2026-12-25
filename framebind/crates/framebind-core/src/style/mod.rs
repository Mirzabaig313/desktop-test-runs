//! Paint-only element styles. Lengths are logical pixels (dp); paint multiplies them by the
//! viewport scale.

use framebind_layout::MAX_DP;
use framebind_render::color::Rgba;

mod glass;
mod plain_visual;

pub use glass::{
    GLASS_LARGE_DP, GLASS_SMALL_DP, GlassModel, GlassOutline, GlassRim, GlassShadow, GlassStyle,
};
pub(crate) use plain_visual::PlainVisual;

/// How an element paints itself. Changing it repaints without a relayout.
///
/// More properties may come, so outside this crate it is built from [`Visual::default`] (no
/// background, border or shadow, square corners, opaque, no clip) with the builder methods,
/// each setting one field: `Visual::default().background(c).radii([8.0; 4])`. The fields stay
/// readable.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Visual {
    /// The fill of the element's box; `None` paints none.
    pub background: Option<Rgba>,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// Border width and color, drawn inside the element's box.
    pub border: Option<(f32, Rgba)>,
    /// A drop shadow under the element's box.
    pub shadow: Option<ShadowStyle>,
    /// Draws the element's box as glass: what was painted before it shows through, blurred and
    /// tinted as the [`GlassStyle`] says. `None`, the default, draws none. The glass has its own
    /// border and fallback fill, so an element with glass paints neither its
    /// [`Visual::background`] nor its [`Visual::border`]: with both set, the glass alone is
    /// drawn. Its shadow, its corner radii and its children are as without glass.
    ///
    /// A build without the `glass` feature, and a renderer that draws no glass, fill the box with
    /// [`GlassStyle::fallback`] and its border.
    ///
    /// **A secret is never read through glass.** Where the glass could show a secret painted
    /// before it, it draws its fallback too, opaque whatever its alpha. What counts is
    /// everything the blur and the lens read: the blur reaches past the element's box, and the
    /// lens under the part of the box that a clip hides.
    ///
    /// Covered by itself:
    /// - a text input whose kind or buffer is a secret
    ///   ([`InputKind::holds_secret`](crate::InputKind::holds_secret)), from the time it first was
    ///   one until its element goes, with everything drawn in it;
    /// - text in a [`TextStyle::sensitive`](crate::TextStyle) style, a canvas's included.
    ///
    /// Nothing else is known to be a secret. An app marks it with
    /// [`BuildCx::mark_secret`](crate::BuildCx::mark_secret): a code drawn on a canvas as shapes,
    /// a picture, an icon, a copy in plain text.
    ///
    /// A frame that paints more than [`MAX_GLASS_SECRETS`](crate::MAX_GLASS_SECRETS) secrets draws
    /// every later glass as its fallback and queues one `GlassSecretsFull` warning
    /// ([`App::take_warnings`](crate::App::take_warnings)). A password field on top of a glass
    /// sheet is painted after it, so it leaves the sheet glass.
    ///
    /// [`Visual::opacity`] fades the surface as a whole, its blur with it; at 0 nothing is drawn.
    /// What lies under it shows through by the rest, as under any solid element that fades, and
    /// so does a secret: a fallback at opacity 0.4 covers it by 0.4, no less than the same
    /// element with a plain background would.
    pub glass: Option<GlassStyle>,
    /// 0..=1, multiplied into the alpha of every color this element and its descendants
    /// paint. Nothing is drawn to an offscreen layer, so overlapping descendants show through each
    /// other instead of fading as one group. Opacity does not affect input: an element with
    /// opacity 0 can still be pressed and tapped. At 0 it and its subtree are left out of the
    /// accessibility tree, as if hidden: use [`Semantics::hidden`](crate::Semantics::hidden) or
    /// no background, not opacity 0, for anything a screen reader must still reach.
    pub opacity: f32,
    /// 0..=1, the alpha of a layer of black laid over the element and its descendants: 0, the
    /// default, changes nothing and 0.3 makes them 30% darker. The red, green and blue of every
    /// colour they paint (boxes, shadows, text, colour emoji, icons, lines, an editor's caret
    /// and selection, a canvas's shapes) are multiplied by `1 - darken` in linear light, and the
    /// alpha is left as it is, so what lies under them is not darkened. Nothing is drawn to an
    /// offscreen layer and no blended quad is added: the scene applies the factor to each colour
    /// as it is drawn (its twin is `Scene::set_darken` in `framebind-render`, which takes the
    /// value in steps of 1/255, as an alpha byte).
    ///
    /// A value nested in another one composes as two black layers do (`p + a - p * a`), and it
    /// composes with [`Visual::opacity`] in either order. Not a number, below 0 and negative
    /// infinity are 0; above 1 and positive infinity are 1. Darken does not affect input or
    /// accessibility.
    ///
    /// It paints what a black layer of the same alpha over the element's box would show, when
    /// the element paints an opaque background with square corners over its whole box at full
    /// opacity, nothing it or its subtree paints falls outside that box (its own shadow, a child
    /// that overflows), and the layer would cover that box and nothing else. Then flat pixels
    /// are equal to the layer's, bit for bit. At a pixel where a translucent edge or shadow
    /// lands (a glyph's edge, an antialiased corner, a shadow's ramp) the two round at different
    /// points and differ by up to one level for each translucent layer on that pixel. Without
    /// such a background it still darkens what the subtree paints, but not what lies under it.
    /// The navigator's dimmed page below a push, measured against a black layer on the reference
    /// renderer in the four dimmed frames of scene S7, differs by 1 level or less in every channel.
    ///
    /// [On-top](crate::BuildCx::set_on_top) elements and the keyboard
    /// [focus ring](crate::Semantics::focus_ring) take no darken from their ancestors: they are
    /// painted after the whole tree, so a black layer over the page would not cover them. An
    /// on-top element's own darken applies to it and its descendants, except a descendant that
    /// is itself on top, which takes none from it.
    pub darken: f32,
    /// Clips the element's descendants to its border box: what they paint outside it is cut
    /// off, and a point outside it never hits them. The clip is a hard-edged rectangle (the
    /// radii do not round it). Descendants lying wholly outside the clip are not painted at
    /// all (see [`BuildCx::bind_transform`](crate::BuildCx::bind_transform)).
    pub clip: bool,
    /// The colour of the keyboard focus ring (see
    /// [`Semantics::focus_ring`](crate::Semantics::focus_ring)): `None` paints it black (white
    /// in the dark theme). Its corners follow [`Visual::radii`], as far out as the ring's
    /// offset and width together (4 dp by default). Like the other colours, it is nothing an
    /// accessibility service sees.
    pub focus_ring: Option<Rgba>,
    /// How wide the focus ring is, in dp: [`FOCUS_RING_WIDTH_DP`] by default. The paint walk
    /// holds it to 0..=[`MAX_FOCUS_RING_DP`]; a negative or non-finite value is the default. A
    /// width of 0 draws no ring and no gap.
    pub focus_ring_width: f32,
    /// How far outside the element's box the focus ring starts, in dp:
    /// [`FOCUS_RING_OFFSET_DP`] by default. Held to 0..=[`MAX_FOCUS_RING_DP`] as the width is.
    pub focus_ring_offset: f32,
    /// The colour of the gap between the box and the focus ring, `None` (no gap) by default.
    /// The gap is a band as wide as [`Visual::focus_ring_offset`], drawn under the ring, so a
    /// ring reads on any background. Where the ring does not fit its clip and is drawn over
    /// the box's own edge, the gap is the band just inside the ring.
    pub focus_ring_gap: Option<Rgba>,
}

impl Default for Visual {
    fn default() -> Self {
        Visual {
            background: None,
            radii: [0.0; 4],
            border: None,
            shadow: None,
            glass: None,
            opacity: 1.0,
            darken: 0.0,
            clip: false,
            focus_ring: None,
            focus_ring_width: FOCUS_RING_WIDTH_DP,
            focus_ring_offset: FOCUS_RING_OFFSET_DP,
            focus_ring_gap: None,
        }
    }
}

/// How wide the keyboard focus ring is, in dp, when an element sets no width
/// ([`Visual::focus_ring_width`]).
pub const FOCUS_RING_WIDTH_DP: f32 = 2.0;

/// How far outside the element's box the keyboard focus ring starts, in dp, when an element
/// sets no offset ([`Visual::focus_ring_offset`]).
pub const FOCUS_RING_OFFSET_DP: f32 = 2.0;

/// The largest focus ring width and offset the paint walk draws: a larger value is held to it.
pub const MAX_FOCUS_RING_DP: f32 = 8.0;

/// The largest scale `bind_transform` paints: a larger factor is clamped to it. Glyphs and icons
/// keep the raster made at the unscaled size and are drawn larger and sampled linearly, so they
/// look softer than at scale 1; the doc of [`Transform::scale`] says more.
pub const MAX_TRANSFORM_SCALE: f32 = 8.0;

/// The smallest scale `bind_transform` paints: a negative factor is clamped to it. At 0 none of
/// the element's subtree is painted.
pub const MIN_TRANSFORM_SCALE: f32 = 0.0;

/// The paint transform of an element's children
/// ([`BuildCx::bind_transform`](crate::BuildCx::bind_transform)): a uniform scale about a pivot,
/// then a translation in dp. A child's point `q` (dp, as laid out) is painted at
/// `P + scale * (q - P) + (dx, dy)`, where `P` is the pivot on the binding element's box as it
/// is painted. Transforms nest: the translation of an inner one is in the dp of its own parent,
/// so an outer scale shrinks it with everything else.
///
/// The paint walk applies the scale to the subtree: boxes, radii, borders, shadows, text, icons,
/// canvases, clips and the focus ring. Layout does not change. A scale of 0 paints nothing of
/// the subtree. A scale of exactly 1 paints what no transform paints, bit for bit.
///
/// Input and accessibility follow the paint. Hit boxes and accessibility bounds are the boxes as
/// drawn. A handler's position is in the element's own dp as laid out: the pointer's distance
/// from the drawn top-left divided by the element's zoom, the product of the scales above it.
/// A pan's distances and velocity stay in screen dp, and
/// [`PanEvent::zoom`](crate::PanEvent::zoom) is what to divide them by to move content by the
/// finger: a translation bound under a scale is drawn that many times as far. An editor's caret
/// and selection stay in its own dp, and [`EditGeometry::zoom`](crate::EditGeometry::zoom) and
/// [`EditGeometry::window_origin`](crate::EditGeometry::window_origin) say where they are drawn.
///
/// It may gain more kinds, so it is built with [`Transform::translate`], [`Transform::scale`],
/// [`Transform::scale_about`] or [`Transform::default`] (the identity), never as a literal; the
/// fields stay readable.
///
/// Adding a kind means updating everything that assumes the existing ones: `bind_transform`
/// destructures it exhaustively, so a new field fails to compile there, and a test of the
/// canvas's painter does the same.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Transform {
    /// Horizontal translation in dp (positive is right), applied after the scale.
    pub dx: f32,
    /// Vertical translation in dp (positive is down), applied after the scale.
    pub dy: f32,
    /// The uniform scale factor; 1 is no scale. `bind_transform` clamps it to
    /// [`MIN_TRANSFORM_SCALE`]..=[`MAX_TRANSFORM_SCALE`] and takes NaN as 1.
    pub scale: f32,
    /// The point the scale leaves in place, as fractions of the binding element's border box:
    /// (0, 0) is its top-left corner and (0.5, 0.5), the default, its centre. `bind_transform`
    /// clamps each fraction to 0..=1 and takes NaN as 0.5.
    pub pivot: (f32, f32),
}

impl Transform {
    /// The identity: nothing moves, nothing scales.
    pub const IDENTITY: Transform = Transform {
        dx: 0.0,
        dy: 0.0,
        scale: 1.0,
        pivot: PIVOT_CENTER,
    };

    /// A translation by `(dx, dy)` dp.
    pub const fn translate(dx: f32, dy: f32) -> Transform {
        Transform {
            dx,
            dy,
            ..Transform::IDENTITY
        }
    }

    /// A scale by `factor` about the centre of the binding element's box, with no translation.
    ///
    /// Text is laid out once at its unscaled size and its glyphs keep that raster, drawn
    /// `factor` times as large and sampled linearly from the unscaled raster, so text and icons
    /// look softer than at scale 1; a scaled colour glyph is filtered as a straight colour, so its
    /// edge reads slightly darker than a premultiplied blend. At exactly 1 they are drawn as
    /// without a transform. A canvas's text and icons (made through its
    /// [`Painter`](crate::Painter)) are made again at the scaled size.
    pub const fn scale(factor: f32) -> Transform {
        Transform {
            scale: factor,
            ..Transform::IDENTITY
        }
    }

    /// A scale by `factor` about `pivot`, fractions of the binding element's box ((0, 0) is its
    /// top-left corner, (0.5, 0.5) its centre), with no translation.
    pub const fn scale_about(factor: f32, pivot: (f32, f32)) -> Transform {
        Transform {
            scale: factor,
            pivot,
            ..Transform::IDENTITY
        }
    }

    /// This transform with a further translation of `(dx, dy)` dp added, applied after the
    /// scale: a menu that grows from its anchor and slides.
    #[must_use]
    pub const fn then_translate(self, dx: f32, dy: f32) -> Transform {
        Transform {
            dx: self.dx + dx,
            dy: self.dy + dy,
            ..self
        }
    }
}

/// The centre of a box as a pivot.
const PIVOT_CENTER: (f32, f32) = (0.5, 0.5);

impl Default for Transform {
    fn default() -> Self {
        Transform::IDENTITY
    }
}

impl Visual {
    /// Sets [`Visual::background`]: a color, or `None` for none.
    #[must_use]
    pub fn background(mut self, c: impl Into<Option<Rgba>>) -> Self {
        self.background = c.into();
        self
    }

    /// Sets [`Visual::radii`]: top-left, top-right, bottom-right, bottom-left.
    #[must_use]
    pub fn radii(mut self, radii: [f32; 4]) -> Self {
        self.radii = radii;
        self
    }

    /// Sets [`Visual::border`]: its width and color, or `None` for none.
    #[must_use]
    pub fn border(mut self, border: impl Into<Option<(f32, Rgba)>>) -> Self {
        self.border = border.into();
        self
    }

    /// Sets [`Visual::shadow`], or `None` for none.
    #[must_use]
    pub fn shadow(mut self, shadow: impl Into<Option<ShadowStyle>>) -> Self {
        self.shadow = shadow.into();
        self
    }

    /// Sets [`Visual::glass`], or `None` for none.
    #[must_use]
    pub fn glass(mut self, glass: impl Into<Option<GlassStyle>>) -> Self {
        self.glass = glass.into();
        self
    }

    /// Sets [`Visual::opacity`].
    #[must_use]
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// Sets [`Visual::darken`].
    #[must_use]
    pub fn darken(mut self, darken: f32) -> Self {
        self.darken = darken;
        self
    }

    /// Sets [`Visual::clip`].
    #[must_use]
    pub fn clip(mut self, clip: bool) -> Self {
        self.clip = clip;
        self
    }

    /// Sets [`Visual::focus_ring`]: its colour, or `None` for the default.
    #[must_use]
    pub fn focus_ring(mut self, c: impl Into<Option<Rgba>>) -> Self {
        self.focus_ring = c.into();
        self
    }

    /// Sets [`Visual::focus_ring_width`].
    #[must_use]
    pub fn focus_ring_width(mut self, width: f32) -> Self {
        self.focus_ring_width = width;
        self
    }

    /// Sets [`Visual::focus_ring_offset`].
    #[must_use]
    pub fn focus_ring_offset(mut self, offset: f32) -> Self {
        self.focus_ring_offset = offset;
        self
    }

    /// Sets [`Visual::focus_ring_gap`]: the gap's colour, or `None` for no gap.
    #[must_use]
    pub fn focus_ring_gap(mut self, c: impl Into<Option<Rgba>>) -> Self {
        self.focus_ring_gap = c.into();
        self
    }
}

/// A drop shadow under the element's box.
///
/// It uses the element's top-left radius (`radii[0]`) for every corner: there are no
/// per-corner shadow radii.
///
/// More properties may come, so outside this crate it is built with [`ShadowStyle::new`]; the
/// fields stay readable and assignable.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShadowStyle {
    /// Vertical offset in dp (positive is down).
    pub dy: f32,
    /// Blur in dp (the Gaussian's sigma): the shadow fades out within about 3 × `blur` of the
    /// box.
    pub blur: f32,
    /// The shadow's colour at its darkest.
    pub color: Rgba,
}

impl ShadowStyle {
    /// A shadow `dy` dp below the box, blurred by `blur` dp, in `color`.
    pub const fn new(dy: f32, blur: f32, color: Rgba) -> Self {
        ShadowStyle { dy, blur, color }
    }
}

/// A non-negative finite length: NaN, infinities and negatives become 0, huge values `MAX_DP`.
pub(crate) fn length(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, MAX_DP)
    } else {
        0.0
    }
}

/// `e` with every side made a [`length`]: a padding or a hit outset is never negative, NaN or
/// infinite, and a huge side stops at `MAX_DP`.
pub(crate) fn clamped_edges(e: framebind_layout::Edges) -> framebind_layout::Edges {
    framebind_layout::Edges {
        top: length(e.top),
        end: length(e.end),
        bottom: length(e.bottom),
        start: length(e.start),
    }
}

/// A finite offset that may be negative.
pub(crate) fn offset(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_DP, MAX_DP)
    } else {
        0.0
    }
}

/// `t` made safe to paint: translations finite and within ±`MAX_DP` (NaN and an infinity are 0),
/// the scale within its limits (NaN is 1, an infinity is the nearest limit), each pivot
/// fraction in 0..=1 (NaN is the centre, an infinity the nearest end).
///
/// Exhaustive on purpose: a field added to [`Transform`] stops this compiling, and must then be
/// clamped, reach the element, the paint walk, hit testing and the canvas's `Painter`.
pub(crate) fn clamped_transform(t: Transform) -> Transform {
    let Transform {
        dx,
        dy,
        scale,
        pivot,
    } = t;
    Transform {
        dx: offset(dx),
        dy: offset(dy),
        scale: transform_scale(scale),
        pivot: (pivot_fraction(pivot.0), pivot_fraction(pivot.1)),
    }
}

/// A scale factor within [`MIN_TRANSFORM_SCALE`]..=[`MAX_TRANSFORM_SCALE`]; NaN means "not set"
/// (no scale).
fn transform_scale(v: f32) -> f32 {
    if v.is_nan() {
        1.0
    } else {
        v.clamp(MIN_TRANSFORM_SCALE, MAX_TRANSFORM_SCALE)
    }
}

/// A pivot fraction in 0..=1; NaN is the centre.
fn pivot_fraction(v: f32) -> f32 {
    if v.is_nan() {
        PIVOT_CENTER.0
    } else {
        v.clamp(0.0, 1.0)
    }
}

/// Opacity in 0..=1; NaN means "not set" (fully opaque).
pub(crate) fn opacity(v: f32) -> f32 {
    if v.is_nan() { 1.0 } else { v.clamp(0.0, 1.0) }
}

/// Darken in 0..=1; NaN means "not set" (no darken), unlike [`opacity`], whose "not set" is 1.
pub(crate) fn darken(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

/// The darken of two black layers, `outer` over `inner`'s element: `outer + inner - outer *
/// inner`, written so that it is exact at both ends: `inner` itself for an `outer` of 0, and 1
/// for an `outer` of 1.
pub(crate) fn compose_darken(outer: f32, inner: f32) -> f32 {
    outer + inner * (1.0 - outer)
}

/// `c` with its alpha multiplied by `opacity` (0..=1).
pub(crate) fn fade(c: Rgba, opacity: f32) -> Rgba {
    if opacity >= 1.0 {
        return c;
    }
    let a = (f32::from(c.3) * opacity).round().clamp(0.0, 255.0) as u8;
    Rgba(c.0, c.1, c.2, a)
}

#[cfg(test)]
mod tests;
