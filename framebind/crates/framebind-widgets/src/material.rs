//! Materials: what a bar, a floating button, a sheet, a card, a sidebar or a snackbar is made of,
//! per look.

use framebind_core::{GlassLevel, GlassModel, GlassStyle, Rgba, Visual};

use crate::hover::{blended, over, to_light, to_srgb};
use crate::theme::{ColorRole, Colors};

/// The kind of surface a widget asks for, so a look decides what it is made of. A widget asks
/// for a role, never for glass. More roles may come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MaterialRole {
    /// A bar over content: a top bar, a tab bar.
    Bar,
    /// A control that floats over content.
    Floating,
    /// A sheet, a dialog or a menu.
    Sheet,
    /// A card or a group of rows.
    Card,
    /// The pane of a [`sidebar`](fn@crate::sidebar).
    Sidebar,
    /// A snackbar's bar. On a solid one its words are in `Surface`, as its default is the inverse
    /// `OnSurface`; on glass they are in `OnSurface`.
    Snackbar,
}

/// The tokens of a see-through surface: one whole [`GlassStyle`] at each of five anchors of the
/// app's glass level ([`Env::glass_level`](framebind_core::Env::glass_level)), at the fractions 0
/// (clear), 0.25, 0.5, 0.75 and 1 (tinted). At a level between two of them a widget draws their
/// mix, every number of it ([`GlassStyle::mix`]), worked out when the level, the material or the
/// theme changes, never in a frame.
///
/// A surface whose five tints are opaque lets nothing through: a widget paints it as a plain
/// fill of [`GlassStyle::fallback`] with its border, and no blur is drawn for it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassTokens {
    /// The glass at the fractions 0, 0.25, 0.5, 0.75 and 1 of the level.
    pub anchors: [GlassStyle; 5],
}

/// The fractions of the level at which [`GlassTokens::anchors`] lie.
const ANCHOR_FRACTIONS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

impl GlassTokens {
    /// Glass that is `style` at every level.
    pub const fn new(style: GlassStyle) -> Self {
        Self {
            anchors: [style; 5],
        }
    }

    /// Glass of five anchors, at the fractions 0, 0.25, 0.5, 0.75 and 1 of the level.
    pub const fn from_anchors(anchors: [GlassStyle; 5]) -> Self {
        Self { anchors }
    }

    /// The glass at `level`: an anchor where the level is one, and the mix of its two neighbours
    /// ([`GlassStyle::mix`]) between them.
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

    /// The glass in the middle of the level, which a surface with nothing see-through reads its
    /// fallback and border from.
    fn middle(&self) -> &GlassStyle {
        &self.anchors[2]
    }

    /// Whether nothing shows through at any level.
    fn is_opaque(&self) -> bool {
        self.anchors.iter().all(|style| style.tint.3 == u8::MAX)
    }
}

/// What a [`MaterialRole`] is made of. More kinds may come.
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
    /// The colour a surface of this material is filled with in `colors`: a solid's role, or a
    /// glass's `fallback`, the fill drawn where no glass is.
    pub fn fill(self, colors: &Colors) -> Rgba {
        self.solid(colors).0
    }

    /// The fill and the border of this material with nothing see-through: a solid's colour with no
    /// border, or a glass's `fallback` with its `border` when that is wider than 0. For what is
    /// drawn on a canvas, which draws no glass.
    pub(crate) fn solid(self, colors: &Colors) -> (Rgba, Option<(f32, Rgba)>) {
        match self {
            Material::Solid(role) => (colors.get(role), None),
            Material::Glass(glass) => (glass.middle().fallback, edge_of(glass.middle())),
        }
    }

    /// What a surface of this material is drawn with. `level` is asked only for a glass that lets
    /// something through, so a binding of any other surface does not follow it.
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

/// The border of `style`, or none where its width is 0.
fn edge_of(style: &GlassStyle) -> Option<(f32, Rgba)> {
    (style.border.0 > 0.0).then_some(style.border)
}

/// What a surface is drawn with, put on an element's [`Visual`] with [`Surface::on`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Surface {
    /// A fill, or none, with its border.
    Plain(Option<Rgba>, Option<(f32, Rgba)>),
    Glass(GlassStyle),
}

impl Surface {
    /// A plain fill with no border.
    pub(crate) const fn fill(color: Option<Rgba>) -> Surface {
        Surface::Plain(color, None)
    }

    /// The material's own border.
    pub(crate) fn border(&self) -> Option<(f32, Rgba)> {
        match self {
            Surface::Plain(_, border) => *border,
            Surface::Glass(style) => edge_of(style),
        }
    }

    /// `visual` filled with this, with `edge` as its border. Glass goes on the element that has
    /// the corners and the shadow.
    pub(crate) fn on(self, visual: Visual, edge: Option<(f32, Rgba)>) -> Visual {
        match self {
            Surface::Plain(fill, _) => visual.background(fill).border(edge),
            Surface::Glass(style) => {
                let (width, color) = edge.unwrap_or((0.0, Rgba(0, 0, 0, 0)));
                visual.glass(style.with_border(width, color))
            }
        }
    }

    /// This with the colour `top` laid over it at `strength` (0 to 1): over a fill, and over a
    /// glass and its fallback, so a press shows whichever is drawn. At 0 it is unchanged.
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

/// A colour laid over glass, as its tone curve can hold it: a grey, at an alpha that works on
/// sRGB-encoded values.
///
/// The curve gives a luma and what is left of the backdrop's chroma, so a grey laid over the glass is
/// exact before the rim, and a colour loses its own chroma: each channel is off by at most the alpha
/// times the channel's distance from the colour's luma (1.5 levels for the look's grey-blue fills at
/// 0.2, up to 28 for a pure blue at 0.2). The renderer blends an overlay in linear light, and the
/// curve on encoded values: the alpha is the one that gives the linear blend's result over the glass's
/// `fallback`, the colour that stands for the glass, so a press is the same step on both. The rim of
/// light lies over it.
///
/// A curve may give white more than 1, which is drawn as 1. The overlay lies over what is drawn: with it
/// the curve ends at 1 for white, or the part past 1 would take away from the step seen there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ToneLayer {
    pub(crate) grey: f32,
    pub(crate) alpha: f32,
    /// How much of the overlay is there, 0 to 1: the part past white goes as it comes.
    pub(crate) strength: f32,
}

impl ToneLayer {
    /// `top` at `strength`, over glass whose fallback is `under`.
    fn over(under: Rgba, top: Rgba, strength: f32) -> ToneLayer {
        let strength = strength.min(1.0);
        let share = f32::from(top.3) / 255.0 * strength;
        let (from, to) = (luma(under), luma(top));
        let blend = to_light(from) * (1.0 - share) + to_light(to) * share;
        // The two too near each other to tell a step: the alpha as it is.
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

    /// `model` with this laid over its toned colour: `(1 - alpha) tone + alpha grey`, the tone brought
    /// down to 1 for white by its square term, which leaves dark backdrops as they are.
    pub(crate) fn on(self, mut model: GlassModel) -> GlassModel {
        let [q0, q1, q2, _] = model.tone;
        model.tone[2] -= self.strength * (q0 + q1 + q2 - 1.0).max(0.0);
        let [q0, q1, q2, s] = model.tone.map(|q| q * (1.0 - self.alpha));
        model.tone = [q0 + self.alpha * self.grey, q1, q2, s];
        model
    }
}

/// The Rec. 709 luma of `c`'s sRGB-encoded channels, 0 to 1: what the glass's tone reads.
fn luma(c: Rgba) -> f32 {
    (0.2126 * f32::from(c.0) + 0.7152 * f32::from(c.1) + 0.0722 * f32::from(c.2)) / 255.0
}

/// One [`Material`] per [`MaterialRole`]. Read it from
/// [`Theme::materials`](crate::Theme::materials); more roles may come.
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
    /// Every role a solid `Surface` but `Sidebar`, which is `Chrome`, and `Snackbar`, which is
    /// `OnSurface`: what
    /// [`Theme::new`](crate::Theme::new) starts with.
    pub(crate) const SOLID: Materials = Materials::new(
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
    );

    /// Materials of one `Material` for each of the first four roles, in the order of
    /// [`MaterialRole`], a sidebar of solid [`ColorRole::Chrome`] and a snackbar of solid
    /// [`ColorRole::OnSurface`], which [`Materials::with_sidebar`] and
    /// [`Materials::with_snackbar`] change.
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
    /// Every role a solid [`ColorRole::Surface`] but the sidebar, which is [`ColorRole::Chrome`],
    /// and the snackbar, which is [`ColorRole::OnSurface`].
    fn default() -> Self {
        Materials::SOLID
    }
}
