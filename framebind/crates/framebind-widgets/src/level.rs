//! Levels: the corners, line and shadow of raised surfaces.

use framebind_core::{Rgba, ShadowStyle, Visual};

use crate::material::Surface;
use crate::theme::{ColorRole, Colors};

/// The corners, line and shadow of a raised surface. A look sets one per [`Levels`] field.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Level {
    /// In dp.
    pub radius: f32,
    /// The line's width in dp and its colour role. `None` draws none. A line replaces the border of
    /// the surface's [`Material`](crate::Material).
    pub line: Option<(f32, ColorRole)>,
    /// The shadow under the surface. `None` draws none.
    pub shadow: Option<ShadowStyle>,
}

impl Level {
    /// Corners of `radius` dp, with no line and no shadow.
    pub const fn new(radius: f32) -> Self {
        Self {
            radius,
            line: None,
            shadow: None,
        }
    }

    /// This level with [`Level::line`] set.
    #[must_use]
    pub const fn with_line(mut self, width: f32, role: ColorRole) -> Self {
        self.line = Some((width, role));
        self
    }

    /// This level with [`Level::shadow`] set.
    #[must_use]
    pub const fn with_shadow(mut self, shadow: ShadowStyle) -> Self {
        self.shadow = Some(shadow);
        self
    }

    pub(crate) fn edge(
        &self,
        colors: &Colors,
        material_border: Option<(f32, Rgba)>,
    ) -> Option<(f32, Rgba)> {
        self.line
            .map(|(width, role)| (width, colors.get(role)))
            .or(material_border)
    }

    pub(crate) fn visual(&self, colors: &Colors, surface: Surface) -> Visual {
        surface.on(self.shape(), self.edge(colors, surface.border()))
    }

    /// The radius and the shadow only.
    pub(crate) fn shape(&self) -> Visual {
        Visual::default()
            .radii([self.radius; 4])
            .shadow(self.shadow)
    }
}

/// One [`Level`] per kind of raised surface. Read it from [`Theme::levels`](crate::Theme::levels).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Levels {
    /// A [`card`](crate::card).
    pub card: Level,
    /// A menu over content, such as a text field's selection menu.
    pub raised: Level,
    /// A snackbar.
    pub snackbar: Level,
    /// A [`dialog`](crate::dialog).
    pub overlay: Level,
    /// The lift of a control that rests on a surface, such as a segmented control's thumb. Its
    /// radius is not used: the control has its own.
    pub lift: Level,
}

impl Levels {
    /// Levels in the order of the fields, with no lift.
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

    /// The default look's levels at `Density::Touch`, for the light or the `dark` theme.
    pub const fn standard(dark: bool) -> Self {
        crate::soft::levels(dark, false)
    }
}
