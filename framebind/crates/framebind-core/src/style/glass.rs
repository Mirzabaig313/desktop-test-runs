//! The glass style of an element: what a see-through surface is drawn with, in dp.

use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::{Glass, GlassLens, GlassRim as SceneRim, Shadow};

use super::{length, offset};

/// How an element draws itself as glass ([`Visual::glass`](crate::Visual::glass)): the model
/// fitted to Apple's glass ([`GlassModel`]) at two sizes, a shadow under it, a dark outline round it,
/// and a border over it.
/// Lengths are dp.
///
/// The paint walk mixes [`GlassStyle::small`] and [`GlassStyle::large`] by the surface's shorter
/// side as drawn: `t = clamp((shorter dp - 62) / 78, 0, 1)`, the small model at 62 dp and under,
/// the large at 140 dp and over ([`GlassModel::mix`]). The [`GlassStyle::shadow`], where there is
/// one, is drawn under the surface at `t` times its alpha, and the [`GlassStyle::outline`] over the
/// shadow at any size. An element's own [`Visual::shadow`](crate::Visual::shadow) is drawn under
/// both and adds to them: a style on an element with a shadow of its own sets no second one. None of
/// the three is in the backdrop the surface reads.
///
/// A renderer that draws no glass fills the element with `fallback` and the border instead, and
/// so does the paint walk where a secret would show through
/// ([`Visual::glass`](crate::Visual::glass)). A renderer that draws glass fills it so over a picture:
/// while one painted before the element is under it or within its blur's reach. The glass pass draws no
/// picture so far, and without this the element would show what the picture hides. The fallback is always opaque: its alpha is not
/// read, so nothing under it shows. Choose a colour that the element's content reads well on.
/// The `tint` reaches no pixel, of the glass or of the fallback: a look reads it to tell glass that
/// lets nothing through. A colour laid over the glass, as a press lays one, goes into both models'
/// [`GlassModel::tone`].
///
/// More properties may come, so outside this crate it is built with [`GlassStyle::new`] and the
/// `with_*` copies; the fields stay readable. A length that is negative or not finite is drawn
/// as 0, but [`GlassOutline::ends_dp`] may be negative; any other number that is NaN drops the
/// surface, with its shadow and its outline, and the renderer holds every value to
/// its own bound.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassStyle {
    /// The glass's colour, read by a look (not drawn): an opaque tint marks glass that lets
    /// nothing through.
    pub tint: Rgba,
    /// The fill drawn in place of the glass, always opaque: its alpha is not read.
    pub fallback: Rgba,
    /// The border's width in dp and colour, drawn inside the edge; a width of 0 draws none.
    pub border: (f32, Rgba),
    /// The model of a surface 62 dp or less across its shorter side.
    pub small: GlassModel,
    /// The model of a surface 140 dp or more across its shorter side.
    pub large: GlassModel,
    /// The shadow under the surface, or none.
    pub shadow: Option<GlassShadow>,
    /// The dark line round the surface, just outside its edge, or none.
    pub outline: Option<GlassOutline>,
}

/// The numbers of the model fitted to Apple's glass, at one size: the backdrop read through a
/// lens, a sharp and a blurred read of it mixed, a tone curve on the mix's luma, and a rim of
/// light inside the edge. Lengths are dp; the tone, the mix and the rim's levels work on
/// sRGB-encoded values (the rim's in levels of 0 to 255).
///
/// More numbers may come, so outside this crate it is built with [`GlassModel::new`] or from
/// [`GlassModel::IDENTITY`] and the `with_*` copies.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassModel {
    /// The tone curve on the mixed backdrop's luma Y: q0, q1, q2 and s, so that the colour is
    /// `q0 + q1 Y + q2 Y^2 + s (C - Y)`.
    pub tone: [f32; 4],
    /// How much of the sharp read darker than the blurred one shows, then of the sharp read
    /// lighter than it: a_dark, a_light, 0.0 to 1.0.
    pub mix: [f32; 2],
    /// The blurred read's sigma, dp.
    pub blur_dp: f32,
    /// The sharp read's sigma, dp. Up to 2 px as drawn it is the half-size backdrop itself.
    pub sharp_dp: f32,
    /// The lens: its band B, then its curve L, each a fraction of the shorter side and a cap in
    /// dp, the smaller of the two. A curve of 0 bends nothing.
    pub lens: [(f32, f32); 2],
    /// What part of the lens's bend the blurred read takes, 0.0 to 1.0: 0 reads a wide blur straight
    /// under the surface, as Apple's glass does, 1 bends a light one with the sharp read.
    pub blur_bend: f32,
    /// The rim of light inside the edge.
    pub rim: GlassRim,
}

/// The rim of light of a [`GlassModel`]: a thin line and a wider glow falling off inward, each
/// brighter over a dark backdrop, strongest at the top and bottom edges.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassRim {
    /// The line's level (0 to 255), then what a dark backdrop adds to it.
    pub line: [f32; 2],
    /// The glow's level (0 to 255), then what a dark backdrop adds to it.
    pub glow: [f32; 2],
    /// How far in the line falls to 1/e, dp. 0 draws no line.
    pub line_dp: f32,
    /// How far in the glow falls to 1/e, dp. 0 draws no glow.
    pub glow_dp: f32,
    /// How fast the rim fades toward the sides: the power of the edge normal's upright part.
    pub side_power: f32,
    /// What part of the rim the sides keep, 0.0 to 1.0.
    pub floor: f32,
}

/// The shadow under a [`GlassStyle`]: black, moved down by `dy_dp`, blurred by `sigma_dp`, at
/// `alpha` for a surface of the large size and less in step for a smaller one (none at 62 dp).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassShadow {
    /// How far down the shadow lies, dp.
    pub dy_dp: f32,
    /// The shadow's sigma, dp.
    pub sigma_dp: f32,
    /// The black's alpha (0.0 to 1.0) under a surface of the large size.
    pub alpha: f32,
}

/// The outline of a [`GlassStyle`]: a thin black line just outside the edge, which keeps a light
/// surface apart from a light page. It is widest at the straight sides and thins toward the top and
/// the bottom, as Apple's does. Being black over what is there, it draws nothing on a black page.
///
/// It is drawn as one soft-edged black shape under the surface, so under a surface that fades it
/// would show through: its alpha falls with the square of the opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassOutline {
    /// How far past the edge it reaches at the left and the right side, dp.
    pub sides_dp: f32,
    /// How far past the edge it reaches at the top and the bottom, dp. Below 0 it ends under the
    /// surface, so nothing of its soft edge shows there.
    pub ends_dp: f32,
    /// The black's alpha, 0.0 to 1.0.
    pub alpha: f32,
}

/// The sigma of an outline's soft edge, dp: under half a pixel at 2 px a dp, so the line stays one
/// pixel wide and its corners are smooth.
const OUTLINE_SIGMA_DP: f32 = 0.175;

/// The shorter side, in dp, at and under which a surface draws [`GlassStyle::small`].
pub const GLASS_SMALL_DP: f32 = 62.0;
/// The shorter side, in dp, at and over which a surface draws [`GlassStyle::large`].
pub const GLASS_LARGE_DP: f32 = 140.0;

/// `a` moved towards `b` by `share` (0..=1).
fn lerp(a: f32, b: f32, share: f32) -> f32 {
    a * (1.0 - share) + b * share
}

/// `a` moved towards `b` by `share`, each of the arrays' numbers.
fn lerp_n<const N: usize>(a: [f32; N], b: [f32; N], share: f32) -> [f32; N] {
    std::array::from_fn(|i| lerp(a[i], b[i], share))
}

/// The share of the way from the small model to the large one for a shorter side of
/// `shorter_dp`: 0 at [`GLASS_SMALL_DP`] and under, 1 at [`GLASS_LARGE_DP`] and over, and 0
/// for NaN.
pub(crate) fn size_share(shorter_dp: f32) -> f32 {
    let t = (shorter_dp - GLASS_SMALL_DP) / (GLASS_LARGE_DP - GLASS_SMALL_DP);
    if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) }
}

impl GlassRim {
    /// No rim.
    pub const NONE: GlassRim = GlassRim::new([0.0; 2], [0.0; 2], 0.0, 0.0, 0.0, 0.0);

    /// A rim with every number given.
    pub const fn new(
        line: [f32; 2],
        glow: [f32; 2],
        line_dp: f32,
        glow_dp: f32,
        side_power: f32,
        floor: f32,
    ) -> GlassRim {
        GlassRim {
            line,
            glow,
            line_dp,
            glow_dp,
            side_power,
            floor,
        }
    }

    /// This rim moved towards `other` by `share` (0..=1), every number.
    fn mix(self, other: GlassRim, share: f32) -> GlassRim {
        GlassRim {
            line: lerp_n(self.line, other.line, share),
            glow: lerp_n(self.glow, other.glow, share),
            line_dp: lerp(self.line_dp, other.line_dp, share),
            glow_dp: lerp(self.glow_dp, other.glow_dp, share),
            side_power: lerp(self.side_power, other.side_power, share),
            floor: lerp(self.floor, other.floor, share),
        }
    }
}

impl GlassModel {
    /// The backdrop as it is: the identity tone, no blur, no lens, no sharp mix, no rim.
    pub const IDENTITY: GlassModel = GlassModel::new(
        [0.0, 1.0, 0.0, 1.0],
        [0.0; 2],
        0.0,
        0.0,
        [(0.0, 0.0); 2],
        GlassRim::NONE,
    );

    /// A model with these numbers, its blurred read not bent ([`GlassModel::with_blur_bend`]).
    pub const fn new(
        tone: [f32; 4],
        mix: [f32; 2],
        blur_dp: f32,
        sharp_dp: f32,
        lens: [(f32, f32); 2],
        rim: GlassRim,
    ) -> GlassModel {
        GlassModel {
            tone,
            mix,
            blur_dp,
            sharp_dp,
            lens,
            blur_bend: 0.0,
            rim,
        }
    }

    /// This model with [`GlassModel::blur_dp`] set.
    #[must_use]
    pub const fn with_blur_dp(mut self, blur_dp: f32) -> GlassModel {
        self.blur_dp = blur_dp;
        self
    }

    /// This model with [`GlassModel::lens`] set: the band, then the curve, each a fraction of the
    /// shorter side and a cap in dp.
    #[must_use]
    pub const fn with_lens(mut self, band: (f32, f32), curve: (f32, f32)) -> GlassModel {
        self.lens = [band, curve];
        self
    }

    /// This model with [`GlassModel::blur_bend`] set.
    #[must_use]
    pub const fn with_blur_bend(mut self, share: f32) -> GlassModel {
        self.blur_bend = share;
        self
    }

    /// This model with [`GlassModel::rim`] set.
    #[must_use]
    pub const fn with_rim(mut self, rim: GlassRim) -> GlassModel {
        self.rim = rim;
        self
    }

    /// This model moved towards `other` by `share`: 0 (or less, or NaN) is this model, 1 (or
    /// more) `other`, and between them every number lies at that share of the way.
    #[must_use]
    pub fn mix(self, other: GlassModel, share: f32) -> GlassModel {
        if share >= 1.0 {
            return other;
        }
        if share.is_nan() || share <= 0.0 {
            return self;
        }
        let pair = |a: (f32, f32), b: (f32, f32)| (lerp(a.0, b.0, share), lerp(a.1, b.1, share));
        // Every field by name, so that a new one is mixed too.
        GlassModel {
            tone: lerp_n(self.tone, other.tone, share),
            mix: lerp_n(self.mix, other.mix, share),
            blur_dp: lerp(self.blur_dp, other.blur_dp, share),
            sharp_dp: lerp(self.sharp_dp, other.sharp_dp, share),
            lens: [
                pair(self.lens[0], other.lens[0]),
                pair(self.lens[1], other.lens[1]),
            ],
            blur_bend: lerp(self.blur_bend, other.blur_bend, share),
            rim: self.rim.mix(other.rim, share),
        }
    }
}

impl GlassShadow {
    /// A shadow `dy_dp` down, of sigma `sigma_dp`, at `alpha` under a large surface.
    pub const fn new(dy_dp: f32, sigma_dp: f32, alpha: f32) -> GlassShadow {
        GlassShadow {
            dy_dp,
            sigma_dp,
            alpha,
        }
    }

    /// This shadow moved towards `other` by `share` (0..=1), every number.
    fn mix(self, other: GlassShadow, share: f32) -> GlassShadow {
        GlassShadow {
            dy_dp: lerp(self.dy_dp, other.dy_dp, share),
            sigma_dp: lerp(self.sigma_dp, other.sigma_dp, share),
            alpha: lerp(self.alpha, other.alpha, share),
        }
    }
}

impl GlassOutline {
    /// An outline that reaches `sides_dp` past the left and right side and `ends_dp` past the top
    /// and the bottom, black at `alpha`.
    pub const fn new(sides_dp: f32, ends_dp: f32, alpha: f32) -> GlassOutline {
        GlassOutline {
            sides_dp,
            ends_dp,
            alpha,
        }
    }

    /// This outline moved towards `other` by `share` (0..=1), every number.
    fn mix(self, other: GlassOutline, share: f32) -> GlassOutline {
        GlassOutline {
            sides_dp: lerp(self.sides_dp, other.sides_dp, share),
            ends_dp: lerp(self.ends_dp, other.ends_dp, share),
            alpha: lerp(self.alpha, other.alpha, share),
        }
    }
}

/// What lies at `share` between two things a style may lack: one that only an end has goes from or
/// to its own `faded` form.
fn mix_optional<T: Copy>(
    (a, b): (Option<T>, Option<T>),
    faded: impl Fn(T) -> T,
    mix: impl Fn(T, T) -> T,
) -> Option<T> {
    match (a, b) {
        (None, None) => None,
        (Some(a), Some(b)) => Some(mix(a, b)),
        (Some(a), None) => Some(mix(a, faded(a))),
        (None, Some(b)) => Some(mix(faded(b), b)),
    }
}

/// `v` held to 0..=1, and 0 when it is not finite.
fn fraction(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl GlassStyle {
    /// Glass that is filled with `fallback` where no glass is drawn, with `tint` for a look to
    /// read. It draws the backdrop as it is ([`GlassModel::IDENTITY`] at both sizes), with no
    /// shadow, no outline and no border: the `with_*` copies set those.
    pub const fn new(tint: Rgba, fallback: Rgba) -> GlassStyle {
        GlassStyle {
            tint,
            fallback,
            border: (0.0, Rgba(0, 0, 0, 0)),
            small: GlassModel::IDENTITY,
            large: GlassModel::IDENTITY,
            shadow: None,
            outline: None,
        }
    }

    /// This style with [`GlassStyle::border`] `width_dp` wide in `color`.
    #[must_use]
    pub const fn with_border(mut self, width_dp: f32, color: Rgba) -> GlassStyle {
        self.border = (width_dp, color);
        self
    }

    /// This style with the model of a small surface and of a large one.
    #[must_use]
    pub const fn with_model(mut self, small: GlassModel, large: GlassModel) -> GlassStyle {
        self.small = small;
        self.large = large;
        self
    }

    /// This style with a shadow `dy_dp` down, of sigma `sigma_dp`, black at `alpha_large` under
    /// a large surface ([`GlassShadow`]).
    #[must_use]
    pub const fn with_shadow(mut self, dy_dp: f32, sigma_dp: f32, alpha_large: f32) -> GlassStyle {
        self.shadow = Some(GlassShadow::new(dy_dp, sigma_dp, alpha_large));
        self
    }

    /// This style with [`GlassStyle::outline`] reaching `sides_dp` past the left and right side and
    /// `ends_dp` past the top and the bottom, black at `alpha` ([`GlassOutline`]).
    #[must_use]
    pub const fn with_outline(mut self, sides_dp: f32, ends_dp: f32, alpha: f32) -> GlassStyle {
        self.outline = Some(GlassOutline::new(sides_dp, ends_dp, alpha));
        self
    }

    /// This style moved towards `other` by `share`: 0 (or less, or NaN) is this style, 1 (or
    /// more) `other`, and between them every number and every channel of a colour lies at that
    /// share of the way. A shadow or an outline that only one of the two has fades in or out by its
    /// alpha.
    #[must_use]
    pub fn mix(self, other: GlassStyle, share: f32) -> GlassStyle {
        if share >= 1.0 {
            return other;
        }
        if share.is_nan() || share <= 0.0 {
            return self;
        }
        let number = |a: f32, b: f32| lerp(a, b, share);
        // Between two bytes, so the cast keeps the value.
        let byte = |a: u8, b: u8| number(f32::from(a), f32::from(b)).round() as u8;
        let color = |a: Rgba, b: Rgba| {
            Rgba(
                byte(a.0, b.0),
                byte(a.1, b.1),
                byte(a.2, b.2),
                byte(a.3, b.3),
            )
        };
        let shadow = mix_optional(
            (self.shadow, other.shadow),
            |s| GlassShadow { alpha: 0.0, ..s },
            |a, b| a.mix(b, share),
        );
        let outline = mix_optional(
            (self.outline, other.outline),
            |o| GlassOutline { alpha: 0.0, ..o },
            |a, b| a.mix(b, share),
        );
        // Every field by name, so that a new one is mixed too.
        GlassStyle {
            tint: color(self.tint, other.tint),
            fallback: color(self.fallback, other.fallback),
            border: (
                number(self.border.0, other.border.0),
                color(self.border.1, other.border.1),
            ),
            small: self.small.mix(other.small, share),
            large: self.large.mix(other.large, share),
            shadow,
            outline,
        }
    }

    /// The model for a surface whose shorter side is `shorter_dp`, mixed between the two sizes.
    pub(crate) fn model_at(&self, shorter_dp: f32) -> GlassModel {
        self.small.mix(self.large, size_share(shorter_dp))
    }

    /// The scene's glass over `bounds` with `radii` (both in px), its lengths drawn at
    /// `px_per_dp`, faded as a whole by `opacity` (0..=1), its blur too. A length is never NaN;
    /// another number that is NaN stays NaN, so the renderer drops the surface.
    pub(crate) fn in_px(
        &self,
        bounds: Rect,
        radii: [f32; 4],
        px_per_dp: f32,
        opacity: f32,
    ) -> Glass {
        let px = |dp: f32| length(dp) * px_per_dp;
        let shorter_px = bounds.w.abs().min(bounds.h.abs());
        let m = self.model_at(shorter_px / px_per_dp);
        let part = |(fraction, cap_dp): (f32, f32)| {
            let of_side = fraction * shorter_px;
            let cap = px(cap_dp);
            // A NaN fraction stays NaN, for the renderer to drop.
            if of_side > cap { cap } else { of_side }
        };
        Glass {
            bounds,
            radii,
            fallback: opaque(self.fallback),
            border_width: px(self.border.0),
            border: self.border.1,
            blur_px: px(m.blur_dp),
            sharp_px: px(m.sharp_dp),
            tone: m.tone,
            mix: m.mix,
            lens: GlassLens {
                band_px: part(m.lens[0]),
                curve_px: part(m.lens[1]),
                blur_share: m.blur_bend,
            },
            rim: SceneRim {
                line: m.rim.line,
                glow: m.rim.glow,
                line_px: px(m.rim.line_dp),
                glow_px: px(m.rim.glow_dp),
                side_power: m.rim.side_power,
                floor: m.rim.floor,
            },
            fallback_only: false,
            opacity,
        }
    }

    /// The shadow under a surface over `bounds` (px), its lengths drawn at `px_per_dp`, faded by
    /// `opacity`: `None` where the style has none or it would draw nothing.
    pub(crate) fn shadow_in_px(
        &self,
        bounds: Rect,
        radius_px: f32,
        px_per_dp: f32,
        opacity: f32,
    ) -> Option<Shadow> {
        let sh = self.shadow?;
        let t = size_share(bounds.w.abs().min(bounds.h.abs()) / px_per_dp);
        // Within one byte, so the cast keeps the value.
        let a = (fraction(sh.alpha) * t * fraction(opacity) * 255.0).round() as u8;
        (a > 0).then(|| Shadow {
            bounds: Rect {
                y: bounds.y + offset(sh.dy_dp) * px_per_dp,
                ..bounds
            },
            radius: radius_px,
            blur: length(sh.sigma_dp) * px_per_dp,
            color: Rgba(0, 0, 0, a),
        })
    }

    /// The outline round a surface over `bounds` with `radii` (px), its lengths drawn at
    /// `px_per_dp`, faded by the square of `opacity`: a black shape a little larger than the
    /// surface, drawn under it. `None` where the style has none or it would draw nothing.
    pub(crate) fn outline_in_px(
        &self,
        bounds: Rect,
        radii: [f32; 4],
        px_per_dp: f32,
        opacity: f32,
    ) -> Option<Shadow> {
        let line = self.outline?;
        let opacity = fraction(opacity);
        // Within one byte, so the cast keeps the value.
        let a = (fraction(line.alpha) * opacity * opacity * 255.0).round() as u8;
        let (sides, ends) = (
            length(line.sides_dp) * px_per_dp,
            offset(line.ends_dp) * px_per_dp,
        );
        let height = bounds.h + 2.0 * ends;
        // A shape has one radius: the widest corner's, so it shows past no rounder one.
        let radius = radii.into_iter().fold(0.0, f32::max);
        (a > 0 && height > 0.0).then(|| Shadow {
            bounds: Rect {
                x: bounds.x - sides,
                y: bounds.y - ends,
                w: bounds.w + 2.0 * sides,
                h: height,
            },
            radius: if radius > 0.0 {
                (radius + (sides + ends) / 2.0).max(0.0)
            } else {
                0.0
            },
            blur: OUTLINE_SIGMA_DP * px_per_dp,
            color: Rgba(0, 0, 0, a),
        })
    }

    /// How far the shadow and the outline reach past the box, in dp as laid out: 0 where there is
    /// neither.
    pub(crate) fn dark_reach_dp(&self) -> f32 {
        let spread = framebind_render::scene::shadow_spread;
        let shadow = self.shadow.map_or(0.0, |sh| {
            spread(length(sh.sigma_dp)) + offset(sh.dy_dp).abs()
        });
        let outline = self.outline.map_or(0.0, |line| {
            spread(OUTLINE_SIGMA_DP) + length(line.sides_dp).max(offset(line.ends_dp))
        });
        shadow.max(outline)
    }
}

/// `c` with no alpha. A fallback stands in for the glass over a secret, so it must hide what is
/// under it whatever colour an app gave it.
fn opaque(c: Rgba) -> Rgba {
    Rgba(c.0, c.1, c.2, 255)
}
