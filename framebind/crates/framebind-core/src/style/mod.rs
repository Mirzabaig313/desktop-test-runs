//! Styles that change how an element is painted and not how it is laid out. Lengths are in dp.

use framebind_layout::MAX_DP;
use framebind_render::color::Rgba;

mod glass;
mod plain_visual;

pub use glass::{
    GLASS_LARGE_DP, GLASS_SMALL_DP, GlassModel, GlassOutline, GlassRim, GlassShadow, GlassStyle,
};
pub(crate) use plain_visual::PlainVisual;

/// How an element paints itself. A change repaints without a layout.
///
/// Build it from [`Visual::default`] with the methods named after the fields:
/// `Visual::default().background(c).radii([8.0; 4])`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Visual {
    /// The fill of the box.
    pub background: Option<Rgba>,
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub radii: [f32; 4],
    /// Width and colour, drawn inside the box.
    pub border: Option<(f32, Rgba)>,
    /// The shadow under the box.
    pub shadow: Option<ShadowStyle>,
    /// Draws the box as glass: what was painted before it shows through, blurred and tinted. The
    /// glass has its own border and fill, so [`Visual::background`] and [`Visual::border`] are not
    /// drawn. A renderer without glass, or a build without the `glass` feature, draws
    /// [`GlassStyle::fallback`].
    ///
    /// **A secret never shows through glass.** Where the blur or the lens could read a secret
    /// painted before the element, the opaque fallback is drawn. These count as secrets:
    ///
    /// - a text input whose kind or buffer is a secret
    ///   ([`InputKind::holds_secret`](crate::InputKind::holds_secret)), with everything drawn in
    ///   it. It stays one until its element is removed.
    /// - text in a [`TextStyle::sensitive`](crate::TextStyle) style, also on a canvas.
    /// - what the app marks with [`BuildCx::mark_secret`](crate::BuildCx::mark_secret). Mark a code
    ///   drawn as shapes, a picture, an icon and a copy in plain text, which the framework cannot
    ///   recognise.
    ///
    /// After [`MAX_GLASS_SECRETS`](crate::MAX_GLASS_SECRETS) secrets in one frame, every later
    /// glass draws its fallback, and the app queues one `GlassSecretsFull` warning
    /// ([`App::take_warnings`](crate::App::take_warnings)). A password field on a glass sheet is
    /// painted after the sheet and leaves it glass.
    ///
    /// [`Visual::opacity`] fades the whole surface. What lies under it then shows through, a secret
    /// too, as under any element that fades.
    pub glass: Option<GlassStyle>,
    /// 0..=1, multiplied into the alpha of every colour of the element and its descendants.
    /// Overlapping descendants show through each other, because nothing is drawn to an offscreen
    /// layer.
    ///
    /// An element at opacity 0 still takes input, but it and its subtree leave the accessibility
    /// tree. For something invisible that a screen reader should reach, use no background instead.
    pub opacity: f32,
    /// 0..=1, how much black is mixed into the element and its descendants: 0.3 makes them 30%
    /// darker. The colours are multiplied by `1 - darken` in linear light and the alpha stays, so
    /// what lies under them is not darkened. Nested values combine like stacked black layers. NaN
    /// counts as 0.
    ///
    /// Input and accessibility do not change. [On-top](crate::BuildCx::set_on_top) elements and the
    /// [focus ring](crate::Semantics::focus_ring) are painted after the tree and take no darken
    /// from their ancestors.
    pub darken: f32,
    /// Clips the descendants to the border box, for painting and for hits. The clip is a rectangle
    /// and ignores the radii. Descendants wholly outside it are not painted at all.
    pub clip: bool,
    /// The colour of the keyboard focus ring (see
    /// [`Semantics::focus_ring`](crate::Semantics::focus_ring)). `None` is black, or white in the
    /// dark theme. Its corners follow [`Visual::radii`].
    pub focus_ring: Option<Rgba>,
    /// The width of the focus ring in dp, limited to [`MAX_FOCUS_RING_DP`]. A negative or
    /// non-finite value gives the default, [`FOCUS_RING_WIDTH_DP`]. A width of 0 draws no ring and
    /// no gap.
    pub focus_ring_width: f32,
    /// How far outside the box the focus ring starts, in dp, with the same limits.
    /// [`FOCUS_RING_OFFSET_DP`] by default.
    pub focus_ring_offset: f32,
    /// Fills the band between the box and the focus ring, so that the ring stands out on any
    /// background. `None` leaves it empty. A ring that does not fit its clip is drawn over the
    /// box's edge, with the gap just inside it.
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

/// The default width of the keyboard focus ring, in dp.
pub const FOCUS_RING_WIDTH_DP: f32 = 2.0;

/// The default distance of the keyboard focus ring from the box, in dp.
pub const FOCUS_RING_OFFSET_DP: f32 = 2.0;

/// The largest width and offset of a focus ring, in dp.
pub const MAX_FOCUS_RING_DP: f32 = 8.0;

/// The largest scale of a [`Transform`]. Larger factors are clamped to it.
pub const MAX_TRANSFORM_SCALE: f32 = 8.0;

/// The smallest scale of a [`Transform`]. Negative factors are clamped to it. At 0 the subtree is
/// not painted.
pub const MIN_TRANSFORM_SCALE: f32 = 0.0;

/// The paint transform of an element's children
/// ([`BuildCx::bind_transform`](crate::BuildCx::bind_transform)): a uniform scale about a pivot,
/// then a translation in dp. A child's point `q` is painted at `P + scale * (q - P) + (dx, dy)`,
/// with the pivot `P`. Transforms nest: an outer scale also shrinks an inner translation.
///
/// Layout does not change. Everything painted in the subtree is scaled, and hit boxes and
/// accessibility bounds follow the paint. A handler gets positions in the element's own dp as laid
/// out. A pan's distances and velocity stay in screen dp: divide them by
/// [`PanEvent::zoom`](crate::PanEvent::zoom) to move content with the finger. An editor reports
/// where it is drawn with [`EditGeometry::zoom`](crate::EditGeometry::zoom) and
/// [`EditGeometry::window_origin`](crate::EditGeometry::window_origin).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Transform {
    /// Moves right by this many dp, after the scale.
    pub dx: f32,
    /// Moves down by this many dp, after the scale.
    pub dy: f32,
    /// The scale factor, clamped to [`MIN_TRANSFORM_SCALE`]..=[`MAX_TRANSFORM_SCALE`]. NaN counts
    /// as 1.
    pub scale: f32,
    /// The point that the scale leaves in place, as fractions of the element's border box: (0, 0)
    /// is the top-left corner and (0.5, 0.5), the default, the centre. Each is clamped to 0..=1,
    /// and NaN counts as 0.5.
    pub pivot: (f32, f32),
}

impl Transform {
    /// Moves and scales nothing.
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

    /// A scale by `factor` about the centre of the element's box.
    ///
    /// Text and icons are drawn from the raster of their unscaled size, so they look softer than at
    /// scale 1. A canvas's [`Painter`](crate::Painter) makes its text and icons at the scaled size.
    pub const fn scale(factor: f32) -> Transform {
        Transform {
            scale: factor,
            ..Transform::IDENTITY
        }
    }

    /// A scale by `factor` about `pivot`, in fractions of the element's box (see
    /// [`Transform::pivot`]).
    pub const fn scale_about(factor: f32, pivot: (f32, f32)) -> Transform {
        Transform {
            scale: factor,
            pivot,
            ..Transform::IDENTITY
        }
    }

    /// Adds a translation of `(dx, dy)` dp after the scale, for example for a menu that grows from
    /// its anchor and slides.
    #[must_use]
    pub const fn then_translate(self, dx: f32, dy: f32) -> Transform {
        Transform {
            dx: self.dx + dx,
            dy: self.dy + dy,
            ..self
        }
    }
}

const PIVOT_CENTER: (f32, f32) = (0.5, 0.5);

impl Default for Transform {
    fn default() -> Self {
        Transform::IDENTITY
    }
}

impl Visual {
    /// Sets [`Visual::background`].
    #[must_use]
    pub fn background(mut self, c: impl Into<Option<Rgba>>) -> Self {
        self.background = c.into();
        self
    }

    /// Sets [`Visual::radii`].
    #[must_use]
    pub fn radii(mut self, radii: [f32; 4]) -> Self {
        self.radii = radii;
        self
    }

    /// Sets [`Visual::border`].
    #[must_use]
    pub fn border(mut self, border: impl Into<Option<(f32, Rgba)>>) -> Self {
        self.border = border.into();
        self
    }

    /// Sets [`Visual::shadow`].
    #[must_use]
    pub fn shadow(mut self, shadow: impl Into<Option<ShadowStyle>>) -> Self {
        self.shadow = shadow.into();
        self
    }

    /// Sets [`Visual::glass`].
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

    /// Sets [`Visual::focus_ring`].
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

    /// Sets [`Visual::focus_ring_gap`].
    #[must_use]
    pub fn focus_ring_gap(mut self, c: impl Into<Option<Rgba>>) -> Self {
        self.focus_ring_gap = c.into();
        self
    }
}

/// A drop shadow under an element's box. It uses the top-left radius of the box for every corner.
/// Build it with [`ShadowStyle::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShadowStyle {
    /// Vertical offset in dp, positive downward.
    pub dy: f32,
    /// The sigma of the blur in dp. The shadow fades out within about 3 × `blur` of the box.
    pub blur: f32,
    /// The shadow's colour at its darkest.
    pub color: Rgba,
}

impl ShadowStyle {
    /// A shadow `dy` dp below the box, blurred by `blur` dp.
    pub const fn new(dy: f32, blur: f32, color: Rgba) -> Self {
        ShadowStyle { dy, blur, color }
    }
}

/// `v` in 0..=[`MAX_DP`], and 0 when it is not finite.
pub(crate) fn length(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, MAX_DP)
    } else {
        0.0
    }
}

pub(crate) fn clamped_edges(e: framebind_layout::Edges) -> framebind_layout::Edges {
    framebind_layout::Edges {
        top: length(e.top),
        end: length(e.end),
        bottom: length(e.bottom),
        start: length(e.start),
    }
}

/// `v` in ±[`MAX_DP`], and 0 when it is not finite.
pub(crate) fn offset(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_DP, MAX_DP)
    } else {
        0.0
    }
}

/// Destructures `t`, so that a new field cannot be forgotten here.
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

/// NaN means no scale.
fn transform_scale(v: f32) -> f32 {
    if v.is_nan() {
        1.0
    } else {
        v.clamp(MIN_TRANSFORM_SCALE, MAX_TRANSFORM_SCALE)
    }
}

/// NaN means the centre.
fn pivot_fraction(v: f32) -> f32 {
    if v.is_nan() {
        PIVOT_CENTER.0
    } else {
        v.clamp(0.0, 1.0)
    }
}

/// NaN means opaque.
pub(crate) fn opacity(v: f32) -> f32 {
    if v.is_nan() { 1.0 } else { v.clamp(0.0, 1.0) }
}

/// NaN means no darken.
pub(crate) fn darken(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

/// The darken of two stacked black layers. In this form the result is exactly `inner` for an
/// `outer` of 0, and 1 for an `outer` of 1.
pub(crate) fn compose_darken(outer: f32, inner: f32) -> f32 {
    outer + inner * (1.0 - outer)
}

pub(crate) fn fade(c: Rgba, opacity: f32) -> Rgba {
    if opacity >= 1.0 {
        return c;
    }
    let a = (f32::from(c.3) * opacity).round().clamp(0.0, 255.0) as u8;
    Rgba(c.0, c.1, c.2, a)
}

#[cfg(test)]
mod tests;
