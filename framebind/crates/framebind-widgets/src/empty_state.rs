//! What a screen shows in place of content it has none of: see [`empty_state`].

use framebind_core::{Align, BuildCx, ElementId, IconData, Justify, View};

use crate::theme::{ColorRole, SPACE, TypeRole};
use crate::{ButtonVariant, TextValue, button, caption, column, icon, text};

/// The side of an empty state's icon, in dp: larger than a toolbar icon, as it is the screen's
/// one picture.
const ICON_DP: f32 = 48.0;

/// The button of an empty state.
struct StateButton {
    label: TextValue,
    on_tap: Box<dyn FnMut()>,
}

/// A screen with nothing to show: see [`empty_state`].
#[must_use]
pub struct EmptyState {
    title: TextValue,
    message: Option<TextValue>,
    icon: Option<IconData>,
    button: Option<StateButton>,
}

/// A centred column for a screen or list with nothing in it: an optional icon in the
/// `OnSurfaceMuted` colour, the `title` in `Headline` type (a heading), an optional message as a
/// [`caption`](crate::caption) and an optional tonal button, [`SPACE.s`](SPACE) apart and padded
/// [`SPACE.l`](SPACE). It grows to fill its parent and centres the boxes of its parts on both
/// axes. Wrapped lines start at the start of their box: `framebind-core` has no text alignment,
/// so a wrapped title or message is not centred line by line. The app passes its own words.
///
/// To accessibility services it is the heading and the message; the icon is decoration and has
/// no node. Nothing is allocated after the build.
pub fn empty_state(title: impl Into<TextValue>) -> EmptyState {
    EmptyState {
        title: title.into(),
        message: None,
        icon: None,
        button: None,
    }
}

impl EmptyState {
    /// A line under the title, in `Caption` type and the `OnSurfaceMuted` colour.
    pub fn message(mut self, message: impl Into<TextValue>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// A picture above the title, 48 dp square. It is decoration: it has no accessibility node.
    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A tonal button under the message, named `label`, that runs `f` when it is tapped, clicked
    /// by an accessibility service or activated with Enter or Space. One button: a later call
    /// replaces the earlier one.
    pub fn button(mut self, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self {
        self.button = Some(StateButton {
            label: label.into(),
            on_tap: Box::new(f),
        });
        self
    }
}

impl View for EmptyState {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let EmptyState {
            title,
            message,
            icon: picture,
            button: action,
        } = self;
        let mut parts: Vec<Box<dyn View>> = Vec::with_capacity(4);
        if let Some(picture) = picture {
            parts.push(Box::new(
                icon(picture).size(ICON_DP).color(ColorRole::OnSurfaceMuted),
            ));
        }
        parts.push(Box::new(text(title).style(TypeRole::Headline)));
        if let Some(message) = message {
            parts.push(Box::new(caption(message)));
        }
        if let Some(action) = action {
            parts.push(Box::new(
                button(action.label)
                    .variant(ButtonVariant::Tonal)
                    .on_tap(action.on_tap),
            ));
        }
        column(parts)
            .align(Align::Center)
            .justify(Justify::Center)
            .gap(SPACE.s)
            .padding(SPACE.l)
            .grow(1.0)
            .build(cx)
    }
}
