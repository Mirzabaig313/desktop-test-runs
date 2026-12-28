//! Materials: what a look makes bars, sheets, cards and other surfaces of.

use framebind_core::{GlassLevel, GlassModel, GlassStyle, Rgba, Visual};

use crate::hover::{blended, over, to_light, to_srgb};
use crate::theme::{ColorRole, Colors};

/// The kind of surface a widget asks for. The look decides what it is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MaterialRole {
    /// A bar over content, such as a top bar or a tab bar.
    Bar,
    /// A control that floats over content.
    Floating,
    /// A sheet, a dialog or a menu.
    Sheet,
    /// A card or a group of rows.
    Card,
    /// The pane of a [`sidebar`](fn@crate::sidebar).
    Sidebar,
    /// A snackbar. Its text is in `OnSurface` on glass and in `Surface` on a solid material.
    Snackbar,
}

/// A see-through surface: one [`GlassStyle`] at each of five anchors of the app's glass level
/// ([`Env::glass_level`](framebind_core::Env::glass_level)). Between two anchors a widget draws
/// their mix.
///
/// If all five tints are opaque, the surface is a plain fill of [`GlassStyle::fallback`] without
/// blur.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassTokens {
    /// The glass at the levels 0 (clear), 0.25, 0.5, 0.75 and 1 (tinted).
    pub anchors: [GlassStyle; 5],
}

const ANCHOR_FRACTIONS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

impl GlassTokens {
    /// Glass that is the same at every level.
    pub const fn new(style: GlassStyle) -> Self {
        Self {
            anchors: [style; 5],
        }
    }

    /// This glass at the levels 0, 0.25, 0.5, 0.75 and 1.
    pub const fn from_anchors(anchors: [GlassStyle; 5]) -> Self {
        Self { anchors }
    }

    /// The glass at `level`, mixed from the two anchors around it.
    pub fn at(&self, level: GlassLevel) -> GlassStyle {
        let at = level.fraction();
        let low = ANCHOR_FRACTIONS[..4]
            .iter()
            .rposition(|&f| f <= at)
            .unwrap_or(0);
        let share =
            (at - ANCHOR_FRACTIONS[low]) / (ANCHOR_FRACTIONS[low + 1] - ANCHOR_FRACTIONS[low]);
        self.anchors[low].mix(self.anchors[low + 1], share)
    }

    /// An opaque surface takes its fallback and border from here.
    fn middle(&self) -> &GlassStyle {
        &self.anchors[2]
    }

    fn is_opaque(&self) -> bool {
        self.anchors.iter().all(|style| style.tint.3 == u8::MAX)
    }
}

/// What a [`MaterialRole`] is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
#[expect(
    clippy::large_enum_variant,
    reason = "a theme is a `Copy` value, read without an allocation"
)]
pub enum Material {
    /// A plain fill in a theme colour.
    Solid(ColorRole),
    /// A see-through surface.
    Glass(GlassTokens),
}

impl Material {
    /// The fill of this material where no glass is drawn: a solid's colour or a glass's fallback.
    pub fn fill(self, colors: &Colors) -> Rgba {
        self.solid(colors).0
    }

    /// The fill and the border where no glass is drawn, such as on a canvas.
    pub(crate) fn solid(self, colors: &Colors) -> (Rgba, Option<(f32, Rgba)>) {
        match self {
            Material::Solid(role) => (colors.get(role), None),
            Material::Glass(glass) => (glass.middle().fallback, edge_of(glass.middle())),
        }
    }

    /// `level` is called only for glass that lets something through, so other surfaces do not
    /// subscribe to it.
    pub(crate) fn surface(self, colors: &Colors, level: impl FnOnce() -> GlassLevel) -> Surface {
        match self {
            Material::Glass(glass) if !glass.is_opaque() => Surface::Glass(glass.at(level())),
            solid => {
                let (fill, border) = solid.solid(colors);
                Surface::Plain(Some(fill), border)
            }
        }
    }
}

/// `None` where its width is 0.
fn edge_of(style: &GlassStyle) -> Option<(f32, Rgba)> {
    (style.border.0 > 0.0).then_some(style.border)
}

/// What a surface is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Surface {
    Plain(Option<Rgba>, Option<(f32, Rgba)>),
    Glass(GlassStyle),
}

impl Surface {
    pub(crate) const fn fill(color: Option<Rgba>) -> Surface {
        Surface::Plain(color, None)
    }

    pub(crate) fn border(&self) -> Option<(f32, Rgba)> {
        match self {
            Surface::Plain(_, border) => *border,
            Surface::Glass(style) => edge_of(style),
        }
    }

    /// `visual` filled with this, with `edge` as its border.
    pub(crate) fn on(self, visual: Visual, edge: Option<(f32, Rgba)>) -> Visual {
        match self {
            Surface::Plain(fill, _) => visual.background(fill).border(edge),
            Surface::Glass(style) => {
                let (width, color) = edge.unwrap_or((0.0, Rgba(0, 0, 0, 0)));
                visual.glass(style.with_border(width, color))
            }
        }
    }

    /// Lays the colour `top` over it at `strength` (0 to 1), over the glass and over its fallback
    /// alike.
    pub(crate) fn overlaid(self, top: Rgba, strength: f32) -> Surface {
        if strength.is_nan() || strength <= 0.0 {
            return self;
        }
        let laid =
            |rest: Rgba| blended(Some(rest), over(top, Some(rest)), strength).unwrap_or(rest);
        match self {
            Surface::Plain(fill, border) => Surface::Plain(fill.map(laid), border),
            Surface::Glass(mut style) => {
                let layer = ToneLayer::over(style.fallback, top, strength);
                style.small = layer.on(style.small);
                style.large = layer.on(style.large);
                style.fallback = laid(style.fallback);
                Surface::Glass(style)
            }
        }
    }
}

/// A grey laid over glass by changing its tone curve.
///
/// The curve holds a luma and the rest of the backdrop's chroma, so a colour loses its own chroma,
/// which is hardly visible for greyish fills. The renderer blends in linear light and the curve
/// works on encoded values. The alpha is therefore chosen to give the linear blend's result over
/// the glass's `fallback`, and a press is the same step on both.
///
/// A curve can give more than 1 for white, which is drawn as 1. The overlay first brings the curve
/// down to 1 there, or part of the step would be lost.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ToneLayer {
    pub(crate) grey: f32,
    pub(crate) alpha: f32,
    /// From 0 to 1. Scales how far the part above white is brought down.
    pub(crate) strength: f32,
}

impl ToneLayer {
    /// `under` is the glass's fallback.
    fn over(under: Rgba, top: Rgba, strength: f32) -> ToneLayer {
        let strength = strength.min(1.0);
        let share = f32::from(top.3) / 255.0 * strength;
        let (from, to) = (luma(under), luma(top));
        let blend = to_light(from) * (1.0 - share) + to_light(to) * share;
        // The two are too close to tell a step.
        let alpha = if (to - from).abs() < 1.0 / 255.0 {
            share
        } else {
            ((to_srgb(blend) - from) / (to - from)).clamp(0.0, 1.0)
        };
        ToneLayer {
            grey: to,
            alpha,
            strength,
        }
    }

    /// Lays this over `model`. Lowering the square term for white hardly changes dark backdrops.
    pub(crate) fn on(self, mut model: GlassModel) -> GlassModel {
        let [q0, q1, q2, _] = model.tone;
        model.tone[2] -= self.strength * (q0 + q1 + q2 - 1.0).max(0.0);
        let [q0, q1, q2, s] = model.tone.map(|q| q * (1.0 - self.alpha));
        model.tone = [q0 + self.alpha * self.grey, q1, q2, s];
        model
    }
}

/// The Rec. 709 luma of the encoded channels, 0 to 1, as the glass shader reads it.
fn luma(c: Rgba) -> f32 {
    (0.2126 * f32::from(c.0) + 0.7152 * f32::from(c.1) + 0.0722 * f32::from(c.2)) / 255.0
}

/// One [`Material`] per [`MaterialRole`]. Read it from
/// [`Theme::materials`](crate::Theme::materials).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Materials {
    /// [`MaterialRole::Bar`].
    pub bar: Material,
    /// [`MaterialRole::Floating`].
    pub floating: Material,
    /// [`MaterialRole::Sheet`].
    pub sheet: Material,
    /// [`MaterialRole::Card`].
    pub card: Material,
    /// [`MaterialRole::Sidebar`].
    pub sidebar: Material,
    /// [`MaterialRole::Snackbar`].
    pub snackbar: Material,
}

impl Materials {
    pub(crate) const SOLID: Materials = Materials::new(
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
    );

    /// Materials for the first four roles, with a sidebar of solid [`ColorRole::Chrome`] and a
    /// snackbar of solid [`ColorRole::OnSurface`].
    pub const fn new(bar: Material, floating: Material, sheet: Material, card: Material) -> Self {
        Self {
            bar,
            floating,
            sheet,
            card,
            sidebar: Material::Solid(ColorRole::Chrome),
            snackbar: Material::Solid(ColorRole::OnSurface),
        }
    }

    /// These materials with [`Materials::sidebar`] set.
    #[must_use]
    pub const fn with_sidebar(mut self, sidebar: Material) -> Self {
        self.sidebar = sidebar;
        self
    }

    /// These materials with [`Materials::snackbar`] set.
    #[must_use]
    pub const fn with_snackbar(mut self, snackbar: Material) -> Self {
        self.snackbar = snackbar;
        self
    }

    /// The material for `role`.
    pub fn get(&self, role: MaterialRole) -> Material {
        match role {
            MaterialRole::Bar => self.bar,
            MaterialRole::Floating => self.floating,
            MaterialRole::Sheet => self.sheet,
            MaterialRole::Card => self.card,
            MaterialRole::Sidebar => self.sidebar,
            MaterialRole::Snackbar => self.snackbar,
        }
    }
}

impl Default for Materials {
    /// Solid surfaces for every role.
    fn default() -> Self {
        Materials::SOLID
    }
}
