//! Levels: the corner radius, line and shadow of a card, a menu, a snackbar and a dialog, per look.

use framebind_core::{Rgba, ShadowStyle, Visual};

use crate::material::Surface;
use crate::theme::{ColorRole, Colors};

/// The edge of a raised surface: how round its corners are, whether a line frames it, and the one
/// shadow it casts. A look sets one per [`Levels`] field; a widget reads it from
/// [`Theme::levels`](crate::Theme::levels). It is `#[non_exhaustive]`, so a field can be added
/// without a breaking change.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Level {
    /// The corner radius in dp.
    pub radius: f32,
    /// The line's width in dp and its colour role; `None` draws no line. A line replaces the
    /// border of the surface's [`Material`](crate::Material).
    pub line: Option<(f32, ColorRole)>,
    /// The shadow under the surface; `None` draws none.
    pub shadow: Option<ShadowStyle>,
}

impl Level {
    /// A level of corners of `radius` dp, with no line and no shadow.
    pub const fn new(radius: f32) -> Self {
        Self {
            radius,
            line: None,
            shadow: None,
        }
    }

    /// This level with a line `width` dp wide in the colour of `role`.
    #[must_use]
    pub const fn with_line(mut self, width: f32, role: ColorRole) -> Self {
        self.line = Some((width, role));
        self
    }

    /// This level with `shadow` under the surface.
    #[must_use]
    pub const fn with_shadow(mut self, shadow: ShadowStyle) -> Self {
        self.shadow = Some(shadow);
        self
    }

    /// The border to draw: the level's line, else `material_border`.
    pub(crate) fn edge(
        &self,
        colors: &Colors,
        material_border: Option<(f32, Rgba)>,
    ) -> Option<(f32, Rgba)> {
        self.line
            .map(|(width, role)| (width, colors.get(role)))
            .or(material_border)
    }

    /// The look of a box of `surface` at this level: the level's line (else the surface's own
    /// border), its radius and its shadow.
    pub(crate) fn visual(&self, colors: &Colors, surface: Surface) -> Visual {
        surface.on(self.shape(), self.edge(colors, surface.border()))
    }

    /// This level's radius and shadow, with no fill and no edge.
    pub(crate) fn shape(&self) -> Visual {
        Visual::default()
            .radii([self.radius; 4])
            .shadow(self.shadow)
    }
}

/// One [`Level`] per kind of raised surface. Read it from [`Theme::levels`](crate::Theme::levels).
/// It is `#[non_exhaustive]`, so a field can be added without a breaking change.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Levels {
    /// A [`card`](crate::card).
    pub card: Level,
    /// A menu over content: a text field's selection menu and a swiped row's sheet.
    pub raised: Level,
    /// A snackbar. It is a field of its own because a look draws a menu with a line and the
    /// snackbar, whose fill is the inverse colour, without one.
    pub snackbar: Level,
    /// A [`dialog`](crate::dialog) and the island it grows from.
    pub overlay: Level,
    /// The small lift of a control that rests on a surface, such as a segmented control's thumb:
    /// its line and its one shadow. The radius is the widget's own, so it is 0 here.
    pub lift: Level,
}

impl Levels {
    /// Levels from one [`Level`] per surface, in the order of the fields.
    pub const fn new(card: Level, raised: Level, snackbar: Level, overlay: Level) -> Self {
        Self {
            card,
            raised,
            snackbar,
            overlay,
            lift: Level::new(0.0),
        }
    }

    /// These levels with [`Levels::lift`] set.
    #[must_use]
    pub const fn with_lift(mut self, lift: Level) -> Self {
        self.lift = lift;
        self
    }

    /// The default look's levels at `Density::Touch` for the light or the `dark` theme: a card
    /// of radius 16 with a 1 dp line and no shadow, a menu of radius 12 with a line and one
    /// shadow, a snackbar of radius 12 with the menu's shadow and no line, and a dialog of
    /// radius 20 with a line and a deeper shadow (the design's E1 to E3).
    pub const fn standard(dark: bool) -> Self {
        crate::soft::levels(dark, false)
    }
}
