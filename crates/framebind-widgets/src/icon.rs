//! The icon widget: a bundled icon ([`crate::icons`]) or any [`IconData`] in a theme colour.

use std::rc::Rc;

use framebind_core::{BuildCx, Dimension, ElementId, IconData, LayoutStyle, View};

use crate::TextValue;
use crate::containers::name_image;
use crate::look::theme_source;
use crate::theme::ColorRole;

/// The size the bundled icons are drawn for, in dp.
pub(crate) const ICON_SIZE: f32 = 24.0;

/// A box of `side` dp that does not shrink.
pub(crate) fn square(side: f32) -> LayoutStyle {
    LayoutStyle {
        width: Dimension::Dp(side),
        height: Dimension::Dp(side),
        shrink: 0.0,
        ..LayoutStyle::default()
    }
}

/// An icon: see [`icon`].
#[must_use]
pub struct Icon {
    icon: IconData,
    size: f32,
    color: ColorRole,
    label: Option<Rc<dyn Fn() -> String>>,
}

/// An icon, 24 dp square in the `OnSurface` colour. It does not grow with the user's font scale.
///
/// Screen readers skip it unless it has a [`label`](Icon::label), which makes it an image with that
/// name.
pub fn icon(icon: IconData) -> Icon {
    Icon {
        icon,
        size: ICON_SIZE,
        color: ColorRole::OnSurface,
        label: None,
    }
}

impl Icon {
    /// The side of the square in dp, 24 by default. A size that is not finite and positive draws
    /// nothing.
    pub fn size(mut self, dp: f32) -> Self {
        self.size = dp;
        self
    }

    /// The colour. [`ColorRole::OnSurface`] by default.
    pub fn color(mut self, role: ColorRole) -> Self {
        self.color = role;
        self
    }

    /// The name for screen readers, which skip the icon otherwise. Leave it out when a text beside
    /// the icon says the same.
    pub fn label(mut self, label: impl Into<TextValue>) -> Self {
        self.label = Some(label.into().into_reader());
        self
    }
}

impl View for Icon {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Icon {
            icon,
            size,
            color,
            label,
        } = self;
        let source = theme_source(cx);
        let e = cx.icon(icon, size, move || source.get().colors.get(color));
        name_image(cx, e, label);
        e
    }
}
