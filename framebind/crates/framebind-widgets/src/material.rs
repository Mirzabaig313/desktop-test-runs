//! Materials: what a bar, a floating button, a sheet or a card is made of, per look.

use framebind_core::Rgba;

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
}

/// The tokens of a see-through surface, in dp. No renderer draws it see-through: a widget paints
/// it as its `fallback` fill with its `border`, one quad.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct GlassTokens {
    /// The colour laid over the blurred content.
    pub tint: Rgba,
    /// The same colour where the content under it is clear.
    pub tint_clear: Rgba,
    /// How far the content under it is blurred.
    pub blur_dp: f32,
    /// How far the surface's edge bends the content under it.
    pub lens_dp: f32,
    /// The bright line along the surface's edge.
    pub highlight: Rgba,
    /// The border's width in dp and colour; a width of 0 draws none.
    pub border: (f32, Rgba),
    /// The solid colour the surface is painted in.
    pub fallback: Rgba,
}

impl GlassTokens {
    /// Glass of these tokens.
    pub const fn new(
        tint: Rgba,
        tint_clear: Rgba,
        blur_dp: f32,
        lens_dp: f32,
        highlight: Rgba,
        border: (f32, Rgba),
        fallback: Rgba,
    ) -> Self {
        Self {
            tint,
            tint_clear,
            blur_dp,
            lens_dp,
            highlight,
            border,
            fallback,
        }
    }
}

/// What a [`MaterialRole`] is made of. More kinds may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Material {
    /// A plain fill in a theme colour.
    Solid(ColorRole),
    /// A see-through surface.
    Glass(GlassTokens),
}

impl Material {
    /// The colour a surface of this material is filled with in `colors`: a solid's role, or a
    /// glass's `fallback`, the fill painted while no renderer draws glass.
    pub fn fill(self, colors: &Colors) -> Rgba {
        self.paint(colors).0
    }

    /// The fill and the border to paint: a solid's colour with no border, or a glass's
    /// `fallback` with its `border` when that is wider than 0.
    pub(crate) fn paint(self, colors: &Colors) -> (Rgba, Option<(f32, Rgba)>) {
        match self {
            Material::Solid(role) => (colors.get(role), None),
            Material::Glass(glass) => (
                glass.fallback,
                (glass.border.0 > 0.0).then_some(glass.border),
            ),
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
}

impl Materials {
    /// Every role a solid `Surface`: what [`Theme::new`](crate::Theme::new) starts with.
    pub(crate) const SOLID: Materials = Materials::new(
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
        Material::Solid(ColorRole::Surface),
    );

    /// Materials of one `Material` per role, in the order of [`MaterialRole`].
    pub const fn new(bar: Material, floating: Material, sheet: Material, card: Material) -> Self {
        Self {
            bar,
            floating,
            sheet,
            card,
        }
    }

    /// The material for `role`.
    pub fn get(&self, role: MaterialRole) -> Material {
        match role {
            MaterialRole::Bar => self.bar,
            MaterialRole::Floating => self.floating,
            MaterialRole::Sheet => self.sheet,
            MaterialRole::Card => self.card,
        }
    }
}

impl Default for Materials {
    /// Every role a solid [`ColorRole::Surface`].
    fn default() -> Self {
        Materials::SOLID
    }
}
