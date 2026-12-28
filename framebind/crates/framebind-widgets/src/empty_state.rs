//! What a screen shows when it has no content: see [`empty_state`].

use framebind_core::{Align, BuildCx, ElementId, IconData, Justify, View};

use crate::theme::{ColorRole, SPACE, TypeRole};
use crate::{ButtonVariant, TextValue, button, caption, column, icon, text};

const ICON_DP: f32 = 48.0;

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

/// A centred column for a screen or a list with nothing in it: a title with an optional icon,
/// message and button. It grows to fill its parent.
///
/// A title or message that wraps is not centred line by line, since text is always aligned to its
/// start. Screen readers read the title as a heading and skip the icon.
pub fn empty_state(title: impl Into<TextValue>) -> EmptyState {
    EmptyState {
        title: title.into(),
        message: None,
        icon: None,
        button: None,
    }
}

impl EmptyState {
    /// A line under the title.
    pub fn message(mut self, message: impl Into<TextValue>) -> Self {
        self.message = Some(message.into());
        self
    }

    /// A picture above the title, 48 dp square. Screen readers skip it.
    pub fn icon(mut self, icon: IconData) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A tonal button under the message that runs `f` when tapped. There is one button: a second
    /// call replaces it.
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
