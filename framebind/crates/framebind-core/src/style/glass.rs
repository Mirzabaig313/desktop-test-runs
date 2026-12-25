//! The glass style of an element: what a see-through surface is drawn with, in dp.

use framebind_render::color::Rgba;
use framebind_render::geometry::Rect;
use framebind_render::scene::{Glass, GlassBand, GlassLift, GlassStop};

use super::length;

/// How an element draws itself as glass ([`Visual::glass`](crate::Visual::glass)): what is under
/// it blurred, saturated, lifted and mixed with `tint`, bent in a band at the edge, with a rim
/// highlight, a bright inner line, a glow and a border over it. Lengths are dp.
///
/// A renderer that draws no glass fills the element with `fallback` and the border instead, and
/// so does the paint walk where a secret would show through
/// ([`Visual::glass`](crate::Visual::glass)). The fallback is always opaque: its alpha is not
/// read, so nothing under it shows. Choose a colour that the element's content reads well on.
///
/// More properties may come, so outside this crate it is built with [`GlassStyle::new`] and the
/// `with_*` copies; the fields stay readable. A length that is negative or not finite is drawn
/// as 0, a NaN saturation or lift as 1, and any other NaN as 0; the renderer holds every value to
/// its own bound.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassStyle {
    /// The colour mixed over the blurred content, by its alpha.
    pub tint: Rgba,
    /// The fill drawn in place of the glass, always opaque: its alpha is not read.
    pub fallback: Rgba,
    /// The border's width in dp and colour, drawn inside the edge; a width of 0 draws none.
    pub border: (f32, Rgba),
    /// How far the content under it is blurred, in dp (the Gaussian's sigma).
    pub blur_dp: f32,
    /// How far in from the edge the content under it is bent, in dp: the rim shows what lies
    /// further in, mirrored. At most a quarter of the shorter side bends.
    pub lens_dp: f32,
    /// The saturation of the blurred content: 1 leaves it, 0 is grey.
    pub saturation: f32,
    /// The contrast and brightness of the blurred content: 1 and 1 leave it.
    pub lift: GlassLift,
    /// How wide the rim highlight is, in dp.
    pub highlight_dp: f32,
    /// The rim highlight: the alpha of a white line along the edge at each stop of the axis from
    /// the top left corner to the bottom right.
    pub highlight: [GlassStop; 5],
    /// The bright line inside the top and left edges: its width in dp and the white's alpha.
    pub specular: (f32, f32),
    /// The brighter band near the edge: its width in dp and the white's alpha at the edge.
    pub glow: (f32, f32),
}

/// A stop of the rim highlight that draws nothing.
const fn no_light(position: f32) -> GlassStop {
    GlassStop {
        position,
        alpha: 0.0,
    }
}

impl GlassStyle {
    /// Glass that mixes `tint` over what is under it and is filled with `fallback` where no glass
    /// is drawn. It blurs, bends and lights nothing and has no border: the `with_*` copies set
    /// those.
    pub const fn new(tint: Rgba, fallback: Rgba) -> GlassStyle {
        GlassStyle {
            tint,
            fallback,
            border: (0.0, Rgba(0, 0, 0, 0)),
            blur_dp: 0.0,
            lens_dp: 0.0,
            saturation: 1.0,
            lift: GlassLift {
                contrast: 1.0,
                brightness: 1.0,
            },
            highlight_dp: 0.0,
            highlight: [
                no_light(0.0),
                no_light(0.25),
                no_light(0.5),
                no_light(0.75),
                no_light(1.0),
            ],
            specular: (0.0, 0.0),
            glow: (0.0, 0.0),
        }
    }

    /// This style with [`GlassStyle::border`] `width_dp` wide in `color`.
    #[must_use]
    pub const fn with_border(mut self, width_dp: f32, color: Rgba) -> GlassStyle {
        self.border = (width_dp, color);
        self
    }

    /// This style with [`GlassStyle::blur_dp`] set.
    #[must_use]
    pub const fn with_blur_dp(mut self, blur_dp: f32) -> GlassStyle {
        self.blur_dp = blur_dp;
        self
    }

    /// This style with [`GlassStyle::lens_dp`] set.
    #[must_use]
    pub const fn with_lens_dp(mut self, lens_dp: f32) -> GlassStyle {
        self.lens_dp = lens_dp;
        self
    }

    /// This style with [`GlassStyle::saturation`] set.
    #[must_use]
    pub const fn with_saturation(mut self, saturation: f32) -> GlassStyle {
        self.saturation = saturation;
        self
    }

    /// This style with [`GlassStyle::lift`] set: the contrast around mid-grey and the brightness.
    #[must_use]
    pub const fn with_lift(mut self, contrast: f32, brightness: f32) -> GlassStyle {
        self.lift = GlassLift {
            contrast,
            brightness,
        };
        self
    }

    /// This style with a rim [`highlight`](GlassStyle::highlight) `width_dp` wide of `stops`,
    /// their positions rising from 0 (the top left corner) to 1 (the bottom right).
    #[must_use]
    pub const fn with_highlight(mut self, width_dp: f32, stops: [GlassStop; 5]) -> GlassStyle {
        self.highlight_dp = width_dp;
        self.highlight = stops;
        self
    }

    /// This style with a [`specular`](GlassStyle::specular) line `width_dp` wide of white at
    /// `alpha`.
    #[must_use]
    pub const fn with_specular(mut self, width_dp: f32, alpha: f32) -> GlassStyle {
        self.specular = (width_dp, alpha);
        self
    }

    /// This style with a [`glow`](GlassStyle::glow) `width_dp` wide of white at `alpha`.
    #[must_use]
    pub const fn with_glow(mut self, width_dp: f32, alpha: f32) -> GlassStyle {
        self.glow = (width_dp, alpha);
        self
    }

    /// This style moved towards `other` by `share`: 0 (or less, or NaN) is this style, 1 (or
    /// more) `other`, and between them every number and every channel of a colour lies at that
    /// share of the way.
    #[must_use]
    pub fn mix(self, other: GlassStyle, share: f32) -> GlassStyle {
        if share >= 1.0 {
            return other;
        }
        if share.is_nan() || share <= 0.0 {
            return self;
        }
        let number = |a: f32, b: f32| a * (1.0 - share) + b * share;
        let pair = |a: (f32, f32), b: (f32, f32)| (number(a.0, b.0), number(a.1, b.1));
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
        // Every field by name, so that a new one is mixed too.
        GlassStyle {
            tint: color(self.tint, other.tint),
            fallback: color(self.fallback, other.fallback),
            border: (
                number(self.border.0, other.border.0),
                color(self.border.1, other.border.1),
            ),
            blur_dp: number(self.blur_dp, other.blur_dp),
            lens_dp: number(self.lens_dp, other.lens_dp),
            saturation: number(self.saturation, other.saturation),
            lift: GlassLift {
                contrast: number(self.lift.contrast, other.lift.contrast),
                brightness: number(self.lift.brightness, other.lift.brightness),
            },
            highlight_dp: number(self.highlight_dp, other.highlight_dp),
            highlight: std::array::from_fn(|i| GlassStop {
                position: number(self.highlight[i].position, other.highlight[i].position),
                alpha: number(self.highlight[i].alpha, other.highlight[i].alpha),
            }),
            specular: pair(self.specular, other.specular),
            glow: pair(self.glow, other.glow),
        }
    }

    /// The scene's glass over `bounds` with `radii` (both in px), its lengths drawn at
    /// `px_per_dp`, faded as a whole by `opacity` (0..=1), its blur too. No number taken
    /// from the style is NaN, whatever the style holds.
    pub(crate) fn in_px(
        &self,
        bounds: Rect,
        radii: [f32; 4],
        px_per_dp: f32,
        opacity: f32,
    ) -> Glass {
        let px = |dp: f32| length(dp) * px_per_dp;
        let white = |alpha: f32| or(alpha, 0.0).clamp(0.0, 1.0);
        let band = |(width_dp, alpha): (f32, f32)| GlassBand {
            width_px: px(width_dp),
            alpha: white(alpha),
        };
        Glass {
            bounds,
            radii,
            tint: self.tint,
            fallback: opaque(self.fallback),
            border_width: px(self.border.0),
            border: self.border.1,
            blur_px: px(self.blur_dp),
            lens_px: px(self.lens_dp),
            saturation: or(self.saturation, 1.0),
            lift: GlassLift {
                contrast: or(self.lift.contrast, 1.0),
                brightness: or(self.lift.brightness, 1.0),
            },
            highlight_width_px: px(self.highlight_dp),
            highlight: self.highlight.map(|stop| GlassStop {
                position: or(stop.position, 0.0),
                alpha: white(stop.alpha),
            }),
            specular: band(self.specular),
            glow: band(self.glow),
            fallback_only: false,
            opacity,
        }
    }
}

/// `c` with no alpha. A fallback stands in for the glass over a secret, so it must hide what is
/// under it whatever colour an app gave it.
fn opaque(c: Rgba) -> Rgba {
    Rgba(c.0, c.1, c.2, 255)
}

/// `v`, or `unset` for a NaN.
fn or(v: f32, unset: f32) -> f32 {
    if v.is_nan() { unset } else { v }
}
