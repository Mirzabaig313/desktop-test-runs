//! Materials: what a bar, a floating button, a sheet, a card, a sidebar or a snackbar is made of,
//! per look.

use framebind_core::{GlassLevel, GlassStyle, Rgba, Visual};

use crate::theme::{ColorRole, Colors};

/// The kind of surface a widget asks for, so a look decides what it is made of. A widget asks
/// for a role, never for glass. More roles may come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// The tokens of a see-through surface: one whole [`GlassStyle`] at each end of the app's glass
/// level ([`Env::glass_level`](framebind_core::Env::glass_level)) and one at its default. At a
/// level between two of them a widget draws their mix, every number of it, so a look may move the
/// blur or the lens with the level as well as the tint.
///
/// A surface whose three tints are opaque lets nothing through: a widget paints it as a plain
/// fill of [`GlassStyle::fallback`] with its border, and no blur is drawn for it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassTokens {
    /// The glass at [`GlassLevel::CLEAR`].
    pub clear: GlassStyle,
    /// The glass at [`GlassLevel::DEFAULT`].
    pub standard: GlassStyle,
    /// The glass at [`GlassLevel::TINTED`].
    pub tinted: GlassStyle,
}

impl GlassTokens {
    /// Glass that is `style` at every level. [`GlassTokens::with_clear`] and
    /// [`GlassTokens::with_tinted`] set the two ends.
    pub const fn new(style: GlassStyle) -> Self {
        Self {
            clear: style,
            standard: style,
            tinted: style,
        }
    }

    /// These tokens with [`GlassTokens::clear`] set.
    #[must_use]
    pub const fn with_clear(mut self, style: GlassStyle) -> Self {
        self.clear = style;
        self
    }

    /// These tokens with [`GlassTokens::tinted`] set.
    #[must_use]
    pub const fn with_tinted(mut self, style: GlassStyle) -> Self {
        self.tinted = style;
        self
    }

    /// The glass at `level`: one of the three where the level is theirs, and the mix of its two
    /// neighbours ([`GlassStyle::mix`]) between them.
    pub fn at(&self, level: GlassLevel) -> GlassStyle {
        let (at, middle) = (level.fraction(), GlassLevel::DEFAULT.fraction());
        if at < middle {
            self.clear.mix(self.standard, at / middle)
        } else {
            let share = (at - middle) / (1.0 - middle);
            self.standard.mix(self.tinted, share)
        }
    }

    /// Whether nothing shows through at any level.
    fn is_opaque(&self) -> bool {
        [self.clear, self.standard, self.tinted]
            .iter()
            .all(|style| style.tint.3 == u8::MAX)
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
            Material::Glass(glass) => (glass.standard.fallback, edge_of(&glass.standard)),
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

    /// This with `change` made to what it is filled with: to a glass's tint, and to its fallback,
    /// so a press shows where no glass is drawn too.
    pub(crate) fn recoloured(self, change: impl Fn(Rgba) -> Rgba) -> Surface {
        match self {
            Surface::Plain(fill, border) => Surface::Plain(fill.map(change), border),
            Surface::Glass(mut style) => {
                style.tint = change(style.tint);
                style.fallback = change(style.fallback);
                Surface::Glass(style)
            }
        }
    }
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
