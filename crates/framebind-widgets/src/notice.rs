//! A message in a box, such as a sign-in error: see [`notice`].

use framebind_core::{
    Align, BuildCx, Direction, Edges, ElementId, LayoutStyle, LiveRegion, View, Visual,
};

use crate::button::{Container, OnContainer};
use crate::look::theme_source;
use crate::theme::{ColorRole, SPACE};
use crate::{ButtonVariant, TextValue, button, text};

/// What a [`notice`] says about its message, which sets its colours. It is `#[non_exhaustive]`,
/// so a tone can be added without a breaking change.
///
/// In the Glass look (`framebind-look-glass`) an info notice's button label is `Primary` on
/// `Fill`, as Glass's tonal buttons are: at `Touch`, about 3.03:1 over a white `Surface` in light
/// (3.95:1 in dark) and 2.31:1 while pressed, on `FillPressed` (3.51:1 in dark). That is the
/// `accent/fill` exception Glass records for its buttons, under 4.5:1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoticeTone {
    /// A message to read: `OnSurface` on `Fill`, and a button label in `Primary`.
    #[default]
    Info,
    /// An error: `OnDangerContainer` on `DangerContainer`, the button's label too.
    Danger,
}

impl NoticeTone {
    /// The box's fill, the message's colour and the button label's colour.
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

/// The button of a notice.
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

/// A box that shows `message`: the theme's medium radius, padded [`SPACE.m`](SPACE), the message
/// in `Body` type, wrapped onto as many lines as it needs and never cut, and an optional button
/// at its end, [`SPACE.s`](SPACE) after the message. The [`tone`](Notice::tone) sets the colours;
/// [`NoticeTone::Info`] by default. The app passes its own words, and shows and hides the notice
/// itself, with [`show_when`](crate::show_when).
///
/// To accessibility services the message is one label whose value is the words, a polite live
/// region: a screen reader speaks it when the notice appears and again each time the words
/// change, and not for a change to the same words. The button keeps its own node. Nothing is
/// allocated after the build; a message that follows signals makes one `String` each time its
/// binding runs.
pub fn notice(message: impl Into<TextValue>) -> Notice {
    Notice {
        message: message.into(),
        tone: NoticeTone::Info,
        button: None,
    }
}

impl Notice {
    /// What the message is: [`NoticeTone::Info`] by default.
    pub fn tone(mut self, tone: NoticeTone) -> Self {
        self.tone = tone;
        self
    }

    /// A button at the end of the box, named `label`, with no container (`FillPressed` while
    /// pressed) and its label in the tone's colour, that runs `f` when it is tapped, clicked by
    /// an accessibility service or activated with Enter or Space. It is drawn at the look's
    /// control height and tapped over its smallest target. One button: a later call replaces the
    /// earlier one.
    pub fn button(mut self, label: impl Into<TextValue>, f: impl FnMut() + 'static) -> Self {
        self.button = Some(NoticeButton {
            label: label.into(),
            on_tap: Box::new(f),
        });
        self
    }
}

/// The notice's button, in a box that does not shrink: a long message wraps instead of
/// squeezing the button's label. It presses to `FillPressed`, a step stronger than the info
/// tone's `Fill`, so the press shows on either tone's box.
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
        // The message takes the room the button leaves, and wraps in it.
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
