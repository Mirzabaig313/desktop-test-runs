//! A message in a box, such as a sign-in error.

use framebind_core::{
    Align, BuildCx, Direction, Edges, ElementId, LayoutStyle, LiveRegion, View, Visual,
};

use crate::button::{Container, OnContainer};
use crate::look::theme_source;
use crate::theme::{ColorRole, SPACE};
use crate::{ButtonVariant, TextValue, button, text};

/// What kind of message a [`notice`] shows, which sets its colours.
///
/// In the Glass look the button label of an info notice has a contrast below 4.5:1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoticeTone {
    /// A message to read.
    #[default]
    Info,
    /// An error.
    Danger,
}

impl NoticeTone {
    fn roles(self) -> (ColorRole, ColorRole, ColorRole) {
        match self {
            NoticeTone::Info => (ColorRole::Fill, ColorRole::OnSurface, ColorRole::Primary),
            NoticeTone::Danger => (
                ColorRole::DangerContainer,
                ColorRole::OnDangerContainer,
                ColorRole::OnDangerContainer,
            ),
        }
    }
}

struct NoticeButton {
    label: TextValue,
    on_tap: Box<dyn FnMut()>,
}

/// A message in a box: see [`notice`].
#[must_use]
pub struct Notice {
    message: TextValue,
    tone: NoticeTone,
    button: Option<NoticeButton>,
}

/// A box with `message`, which wraps and is never cut, and an optional button at its end. Show and
/// hide it with [`show_when`](crate::show_when).
///
/// Screen readers speak the message when the notice appears and whenever its words change.
pub fn notice(message: impl Into<TextValue>) -> Notice {
    Notice {
        message: message.into(),
        tone: NoticeTone::Info,
        button: None,
    }
}

impl Notice {
    /// What kind of message it is. [`NoticeTone::Info`] by default.
    pub fn tone(mut self, tone: NoticeTone) -> Self {
        self.tone = tone;
        self
    }

    /// A button at the end of the box that runs `f` when tapped. There is one button: a second call
    /// replaces it.
    pub fn button(mut self, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self {
        self.button = Some(NoticeButton {
            label: label.into(),
            on_tap: Box::new(f),
        });
        self
    }
}

/// The button in a box that does not shrink, so that a long message wraps and does not squeeze the
/// label.
fn end_button(
    cx: &mut BuildCx,
    action: NoticeButton,
    label_role: ColorRole,
    box_role: ColorRole,
) -> ElementId {
    let built = button(action.label)
        .variant(ButtonVariant::Plain)
        .on_container(OnContainer {
            label: label_role,
            pressed: ColorRole::FillPressed,
            container: Container::Role(box_role),
        })
        .on_tap(action.on_tap)
        .build(cx);
    let slot = cx.element();
    cx.set_children(slot, &[built]);
    cx.bind_layout(slot, || LayoutStyle {
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    slot
}

impl View for Notice {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Notice {
            message,
            tone,
            button: action,
        } = self;
        let (fill, ink, label_role) = tone.roles();
        let source = theme_source(cx);
        let root = cx.element();
        let words = text(message).color(ink).live(LiveRegion::Polite).build(cx);
        cx.bind_layout(words, || LayoutStyle {
            grow: 1.0,
            shrink: 1.0,
            ..LayoutStyle::default()
        });
        let mut parts = vec![words];
        if let Some(action) = action {
            parts.push(end_button(cx, action, label_role, fill));
        }
        cx.set_children(root, &parts);
        cx.bind_layout(root, || LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            gap: SPACE.s,
            padding: Edges::all(SPACE.m),
            ..LayoutStyle::default()
        });
        cx.bind_visual(root, move || {
            let theme = source.get();
            Visual::default()
                .background(Some(theme.colors.get(fill)))
                .radii([theme.radius.m; 4])
        });
        root
    }
}
