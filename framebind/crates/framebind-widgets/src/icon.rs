//! The icon widget: one of the bundled icons ([`crate::icons`]), or any [`IconData`], tinted
//! with a theme colour.

use std::rc::Rc;

use framebind_core::{BuildCx, Dimension, ElementId, IconData, LayoutStyle, Role, Semantics, View};

use crate::TextValue;
use crate::containers::hidden;
use crate::look::theme_source;
use crate::theme::ColorRole;

/// An icon's size when none is given, in dp: the size the bundled icons are drawn for.
pub(crate) const ICON_SIZE: f32 = 24.0;

/// The layout of an icon drawn `side` dp tall, whatever size it was made at: for one that follows
/// the look's type scale.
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

/// `icon`, 24 dp square in the `OnSurface` colour.
///
/// Without a [`label`](Icon::label) it is decoration, hidden from accessibility services (a
/// text beside it says what it means). With one it is an image named by the label.
///
/// It keeps its size whatever the user's font scale: icons are not text, as on Android.
pub fn icon(icon: IconData) -> Icon {
    Icon {
        icon,
        size: ICON_SIZE,
        color: ColorRole::OnSurface,
        label: None,
    }
}

impl Icon {
    /// The side of the square, in dp; 24 by default. A size that is not finite or not
    /// positive draws nothing.
    pub fn size(mut self, dp: f32) -> Self {
        self.size = dp;
        self
    }

    /// The colour; [`ColorRole::OnSurface`] by default.
    pub fn color(mut self, role: ColorRole) -> Self {
        self.color = role;
        self
    }

    /// Says what the icon means, following what `label` reads: accessibility services read it
    /// as an image with this name. Give it to an icon that stands alone; leave it off one
    /// that a text beside it already explains.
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
        match label {
            Some(label) => cx.bind_semantics(e, move || Semantics {
                role: Role::Image,
                label: Some(label()),
                ..Semantics::default()
            }),
            None => cx.bind_semantics(e, hidden),
        }
        e
    }
}
