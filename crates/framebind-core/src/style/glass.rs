//! The glass style of an element, in dp.

use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::{Glass, GlassLens, GlassRim as SceneRim, Shadow};

use super::{length, offset};

/// How an element is drawn as glass ([`Visual::glass`](crate::Visual::glass)): what the surface
/// does to its backdrop at two sizes, and the shadow, outline and border around it. Lengths are in
/// dp. Build it with [`GlassStyle::new`] and the `with_*` methods.
///
/// The paint walk mixes [`GlassStyle::small`] and [`GlassStyle::large`] by the surface's shorter
/// side as drawn, from [`GLASS_SMALL_DP`] to [`GLASS_LARGE_DP`]. An element's own
/// [`Visual::shadow`](crate::Visual::shadow) is drawn in addition to [`GlassStyle::shadow`], so set
/// only one of them. The backdrop contains neither the shadows nor the outline.
///
/// A renderer without glass fills the element with `fallback` and draws the border, and so does the
/// paint walk where a secret would show through. Choose a fallback on which the element's content
/// is easy to read.
///
/// A length that is negative or not finite is drawn as 0. A NaN in any other number drops the
/// surface with its shadow and outline.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassStyle {
    /// The glass's colour, for a look to read. It is not drawn. An opaque tint marks glass that
    /// lets nothing through.
    pub tint: Rgba,
    /// The fill in place of the glass. Always drawn opaque, whatever its alpha.
    pub fallback: Rgba,
    /// Width in dp and colour, drawn inside the edge. A width of 0 draws none.
    pub border: (f32, Rgba),
    /// The model of a surface with a shorter side of [`GLASS_SMALL_DP`] or less.
    pub small: GlassModel,
    /// The model of a surface with a shorter side of [`GLASS_LARGE_DP`] or more.
    pub large: GlassModel,
    /// The shadow under the surface.
    pub shadow: Option<GlassShadow>,
    /// The dark line just outside the surface's edge.
    pub outline: Option<GlassOutline>,
}

/// What a glass surface does to its backdrop, at one size. The backdrop is read through a lens,
/// once sharp and once blurred. The two reads are mixed, a tone curve is applied, and a rim of
/// light is added inside the edge.
///
/// Lengths are in dp. The tone, the mix and the rim work on sRGB-encoded values. Build it with
/// [`GlassModel::new`] or from [`GlassModel::IDENTITY`] and the `with_*` methods.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassModel {
    /// `[q0, q1, q2, s]` of the tone curve. With the colour `C` and its luma `Y`, the result is `q0
    /// + q1 Y + q2 Y^2 + s (C - Y)`.
    pub tone: [f32; 4],
    /// How much of the sharp read shows, from 0 to 1: first where it is darker than the blurred
    /// read, then where it is lighter.
    pub mix: [f32; 2],
    /// The sigma of the blurred read, in dp.
    pub blur_dp: f32,
    /// The sigma of the sharp read, in dp. Up to 2 px as drawn, the half-size backdrop is used as
    /// it is.
    pub sharp_dp: f32,
    /// The lens's band and then its curve. Each is a fraction of the shorter side and a cap in dp,
    /// and the smaller of the two counts. A curve of 0 bends nothing.
    pub lens: [(f32, f32); 2],
    /// How much of the lens's bend the blurred read follows, from 0 to 1. At 0 the blur is read
    /// straight under the surface.
    pub blur_bend: f32,
    /// The rim of light inside the edge.
    pub rim: GlassRim,
}

/// The rim of light of a [`GlassModel`]: a thin line and a wider glow that fall off inward. Both
/// are brighter over a dark backdrop and strongest at the top and bottom edges.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassRim {
    /// The line's level (0 to 255), and what a dark backdrop adds to it.
    pub line: [f32; 2],
    /// The glow's level (0 to 255), and what a dark backdrop adds to it.
    pub glow: [f32; 2],
    /// The distance in dp over which the line falls to 1/e. 0 draws no line.
    pub line_dp: f32,
    /// The distance in dp over which the glow falls to 1/e. 0 draws no glow.
    pub glow_dp: f32,
    /// How fast the rim fades toward the sides: the exponent of the edge normal's vertical part.
    pub side_power: f32,
    /// The part of the rim that the sides keep, from 0 to 1.
    pub floor: f32,
}

/// The black shadow under a [`GlassStyle`]. It is strongest under a surface of the large size and
/// fades to nothing at the small size.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassShadow {
    /// How far down the shadow is moved, in dp.
    pub dy_dp: f32,
    /// The shadow's sigma, in dp.
    pub sigma_dp: f32,
    /// The alpha under a surface of the large size, from 0 to 1.
    pub alpha: f32,
}

/// The outline of a [`GlassStyle`]: a thin black line just outside the edge, which separates a
/// light surface from a light page.
///
/// It is drawn as a black shape under the surface, which a surface that fades would reveal. Its
/// alpha therefore falls with the square of the opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassOutline {
    /// How far it reaches past the left and right edges, in dp.
    pub sides_dp: f32,
    /// How far it reaches past the top and bottom edges, in dp. A negative value ends it under the
    /// surface.
    pub ends_dp: f32,
    /// The alpha, from 0 to 1.
    pub alpha: f32,
}

/// Under half a pixel at 2 px per dp, so the line stays one pixel wide with smooth corners.
const OUTLINE_SIGMA_DP: f32 = 0.175;

/// Up to this shorter side, in dp, a surface draws [`GlassStyle::small`].
pub const GLASS_SMALL_DP: f32 = 62.0;
/// From this shorter side on, in dp, a surface draws [`GlassStyle::large`].
pub const GLASS_LARGE_DP: f32 = 140.0;

fn lerp(a: f32, b: f32, share: f32) -> f32 {
    a * (1.0 - share) + b * share
}

fn lerp_n<const N: usize>(a: [f32; N], b: [f32; N], share: f32) -> [f32; N] {
    std::array::from_fn(|i| lerp(a[i], b[i], share))
}

/// The share of the large model at a shorter side of `shorter_dp`. 0 for NaN.
pub(crate) fn size_share(shorter_dp: f32) -> f32 {
    let t = (shorter_dp - GLASS_SMALL_DP) / (GLASS_LARGE_DP - GLASS_SMALL_DP);
    if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) }
}

impl GlassRim {
    /// No rim.
    pub const NONE: GlassRim = GlassRim::new([0.0; 2], [0.0; 2], 0.0, 0.0, 0.0, 0.0);

    /// A rim with every number given, in the order of the fields.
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
    /// Shows the backdrop as it is.
    pub const IDENTITY: GlassModel = GlassModel::new(
        [0.0, 1.0, 0.0, 1.0],
        [0.0; 2],
        0.0,
        0.0,
        [(0.0, 0.0); 2],
        GlassRim::NONE,
    );

    /// A model with these numbers and a [`GlassModel::blur_bend`] of 0.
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

    /// Sets [`GlassModel::blur_dp`].
    #[must_use]
    pub const fn with_blur_dp(mut self, blur_dp: f32) -> GlassModel {
        self.blur_dp = blur_dp;
        self
    }

    /// Sets [`GlassModel::lens`]. Each argument is a fraction of the shorter side and a cap in dp.
    #[must_use]
    pub const fn with_lens(mut self, band: (f32, f32), curve: (f32, f32)) -> GlassModel {
        self.lens = [band, curve];
        self
    }

    /// Sets [`GlassModel::blur_bend`].
    #[must_use]
    pub const fn with_blur_bend(mut self, share: f32) -> GlassModel {
        self.blur_bend = share;
        self
    }

    /// Sets [`GlassModel::rim`].
    #[must_use]
    pub const fn with_rim(mut self, rim: GlassRim) -> GlassModel {
        self.rim = rim;
        self
    }

    /// Interpolates every number between this model and `other`. A `share` of 0 or less, or NaN,
    /// gives this model, and 1 or more gives `other`.
    #[must_use]
    pub fn mix(self, other: GlassModel, share: f32) -> GlassModel {
        if share >= 1.0 {
            return other;
        }
        if share.is_nan() || share <= 0.0 {
            return self;
        }
        let pair = |a: (f32, f32), b: (f32, f32)| (lerp(a.0, b.0, share), lerp(a.1, b.1, share));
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
    /// A shadow with these numbers, in the order of the fields.
    pub const fn new(dy_dp: f32, sigma_dp: f32, alpha: f32) -> GlassShadow {
        GlassShadow {
            dy_dp,
            sigma_dp,
            alpha,
        }
    }

    fn mix(self, other: GlassShadow, share: f32) -> GlassShadow {
        GlassShadow {
            dy_dp: lerp(self.dy_dp, other.dy_dp, share),
            sigma_dp: lerp(self.sigma_dp, other.sigma_dp, share),
            alpha: lerp(self.alpha, other.alpha, share),
        }
    }
}

impl GlassOutline {
    /// An outline with these numbers, in the order of the fields.
    pub const fn new(sides_dp: f32, ends_dp: f32, alpha: f32) -> GlassOutline {
        GlassOutline {
            sides_dp,
            ends_dp,
            alpha,
        }
    }

    fn mix(self, other: GlassOutline, share: f32) -> GlassOutline {
        GlassOutline {
            sides_dp: lerp(self.sides_dp, other.sides_dp, share),
            ends_dp: lerp(self.ends_dp, other.ends_dp, share),
            alpha: lerp(self.alpha, other.alpha, share),
        }
    }
}

/// Mixes two optional values. A missing one is taken as the `faded` form of the other.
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

/// `v` in 0..=1, and 0 when it is not finite.
fn fraction(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl GlassStyle {
    /// Glass that shows the backdrop as it is, with no shadow, outline or border.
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

    /// Sets [`GlassStyle::border`].
    #[must_use]
    pub const fn with_border(mut self, width_dp: f32, color: Rgba) -> GlassStyle {
        self.border = (width_dp, color);
        self
    }

    /// Sets [`GlassStyle::small`] and [`GlassStyle::large`].
    #[must_use]
    pub const fn with_model(mut self, small: GlassModel, large: GlassModel) -> GlassStyle {
        self.small = small;
        self.large = large;
        self
    }

    /// Sets [`GlassStyle::shadow`]. `alpha_large` is the alpha under a large surface.
    #[must_use]
    pub const fn with_shadow(mut self, dy_dp: f32, sigma_dp: f32, alpha_large: f32) -> GlassStyle {
        self.shadow = Some(GlassShadow::new(dy_dp, sigma_dp, alpha_large));
        self
    }

    /// Sets [`GlassStyle::outline`].
    #[must_use]
    pub const fn with_outline(mut self, sides_dp: f32, ends_dp: f32, alpha: f32) -> GlassStyle {
        self.outline = Some(GlassOutline::new(sides_dp, ends_dp, alpha));
        self
    }

    /// Interpolates every number and colour between this style and `other`. A `share` of 0 or less,
    /// or NaN, gives this style, and 1 or more gives `other`. A shadow or an outline that only one
    /// of them has fades by its alpha.
    #[must_use]
    pub fn mix(self, other: GlassStyle, share: f32) -> GlassStyle {
        if share >= 1.0 {
            return other;
        }
        if share.is_nan() || share <= 0.0 {
            return self;
        }
        let number = |a: f32, b: f32| lerp(a, b, share);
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

    /// The model for a surface with a shorter side of `shorter_dp`.
    pub(crate) fn model_at(&self, shorter_dp: f32) -> GlassModel {
        self.small.mix(self.large, size_share(shorter_dp))
    }

    /// The scene's glass over `bounds` with `radii`, both in px. Lengths are cleaned up here. A NaN
    /// in any other number is passed on, and the renderer then drops the surface.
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
            // `min` would hide a NaN fraction from the renderer.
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

    /// The shadow under a surface over `bounds` (px). `None` when it would draw nothing.
    pub(crate) fn shadow_in_px(
        &self,
        bounds: Rect,
        radius_px: f32,
        px_per_dp: f32,
        opacity: f32,
    ) -> Option<Shadow> {
        let sh = self.shadow?;
        let t = size_share(bounds.w.abs().min(bounds.h.abs()) / px_per_dp);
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

    /// The outline around a surface over `bounds` (px). `None` when it would draw nothing.
    pub(crate) fn outline_in_px(
        &self,
        bounds: Rect,
        radii: [f32; 4],
        px_per_dp: f32,
        opacity: f32,
    ) -> Option<Shadow> {
        let line = self.outline?;
        let opacity = fraction(opacity);
        let a = (fraction(line.alpha) * opacity * opacity * 255.0).round() as u8;
        let (sides, ends) = (
            length(line.sides_dp) * px_per_dp,
            offset(line.ends_dp) * px_per_dp,
        );
        let height = bounds.h + 2.0 * ends;
        // A shadow has a single radius. The largest one never shows past a rounder corner.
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

    /// How far the shadow and the outline reach past the box, in dp as laid out.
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

/// The fallback covers secrets, so it must hide what is under it whatever alpha the app gave.
fn opaque(c: Rgba) -> Rgba {
    Rgba(c.0, c.1, c.2, 255)
}
