//! The text widget.

use std::rc::Rc;

use framebind_core::{BuildCx, ElementId, LiveRegion, Role, Semantics, View};

use crate::TextValue;
use crate::look::theme_source;
use crate::theme::{ColorRole, TypeRole};

/// A text leaf: see [`text`].
#[must_use]
pub struct Text {
    content: TextValue,
    role: TypeRole,
    color: ColorRole,
    /// `None`: the type role's own weight.
    weight: Option<u16>,
    max_lines: Option<u32>,
    sensitive: bool,
    live: LiveRegion,
    name: Option<Rc<dyn Fn() -> String>>,
}

/// A text leaf. `content` is a [`TextValue`]: a fixed text (`"Save"`), or a closure whose text
/// follows the signals it reads. Body type, `OnSurface` color by default.
///
/// To accessibility services it is a label holding the text, or a heading named by it in the
/// `Display`, `Title` and `Headline` styles (a screen reader can move from heading to heading); see
/// [`Text::live`] and [`Text::name`] for the two ways to change that.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{TypeRole, column, text};
///
/// fn app() -> impl View {
///     let unread = signal(3_u32);
///     column((
///         // A fixed text.
///         text("Inbox").style(TypeRole::Title),
///         // A text that follows a signal.
///         text(move || format!("{} unread", unread.get())),
///     ))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn text(content: impl Into<TextValue>) -> Text {
    Text::from_value(content.into())
}

impl Text {
    /// A text leaf over `content`, in the defaults of [`text`].
    pub(crate) fn from_value(content: TextValue) -> Text {
        Text {
            content,
            role: TypeRole::Body,
            color: ColorRole::OnSurface,
            weight: None,
            max_lines: None,
            sensitive: false,
            live: LiveRegion::Off,
            name: None,
        }
    }

    /// The text style; [`TypeRole::Body`] by default.
    pub fn style(mut self, role: TypeRole) -> Self {
        self.role = role;
        self
    }

    /// The text color; [`ColorRole::OnSurface`] by default.
    pub fn color(mut self, role: ColorRole) -> Self {
        self.color = role;
        self
    }

    /// The font weight, in place of the one of the [style](Text::style): 400 is regular and 700
    /// bold, held to 1..=1000. The user's bold text setting still adds to it, so the text
    /// follows that setting with no rebuild. The size and line height stay the role's.
    pub fn weight(mut self, weight: u16) -> Self {
        self.weight = Some(weight);
        self
    }

    /// Cuts the text after `n` lines with an ellipsis.
    pub fn max_lines(mut self, n: u32) -> Self {
        self.max_lines = Some(n);
        self
    }

    /// Marks the text as a secret the app shows, such as a recovery code or a private message: its
    /// layout is kept in no cache and is wiped when it goes, as is the element's copy of the
    /// words ([`TextStyle::sensitive`](framebind_core::TextStyle)), and a glass surface over it
    /// draws solid ([`Visual::glass`](framebind_core::Visual)).
    ///
    /// Give such a text as a closure that reads it where it is kept. A fixed text stays in memory
    /// as long as the widget does and is not wiped. Accessibility services still read the
    /// words out; a value that nobody should hear belongs in a
    /// [`secret_field`](fn@crate::secret_field).
    pub fn sensitive(mut self) -> Self {
        self.sensitive = true;
        self
    }

    /// Whether accessibility services announce the text when it changes without the user
    /// moving to it ([`LiveRegion::Off`] by default). The text keeps the role its style gives
    /// it: a live `Title` is still a heading, announced when it changes, and any other live text
    /// is a label whose value is the text. It is one node, with no hidden copy of the words.
    pub fn live(mut self, live: LiveRegion) -> Self {
        self.live = live;
        self
    }

    /// What accessibility services call the text, following what `name` reads, while its words
    /// stay its value ("Unread notes" for the text "3"). A named text is one label whose value
    /// is the text, whatever its [style](Text::style): a named `Title` is not a heading. Android
    /// speaks it as "name, value".
    pub fn name(mut self, name: impl Into<TextValue>) -> Self {
        self.name = Some(name.into().into_reader());
        self
    }
}

/// Small text in the muted colour, for a line under a title: [`TypeRole::Caption`] in
/// [`ColorRole::OnSurfaceMuted`]. It is a [`Text`], so [`Text::max_lines`], [`Text::live`] and
/// the rest apply; a later [`Text::style`] or [`Text::color`] overrides its type or colour.
pub fn caption(content: impl Into<TextValue>) -> Text {
    text(content)
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted)
}

impl View for Text {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let source = theme_source(cx);
        let Text {
            content,
            role,
            color,
            weight,
            max_lines,
            sensitive,
            live,
            name,
        } = self;
        let content = content.into_reader();
        let read = Rc::clone(&content);
        let e = cx.text(
            move || read(),
            move || {
                let theme = source.get();
                let style = theme.type_scale.get(role);
                let style = weight.map_or(style, |weight| style.with_weight(weight));
                (
                    style
                        .text_style()
                        .with_max_lines(max_lines)
                        .with_sensitive(sensitive),
                    theme.colors.get(color),
                )
            },
        );
        bind_text_semantics(cx, e, role, live, name, content);
        e
    }
}

/// Binds the text's one accessibility node. A name makes it a label whose value is the text,
/// whatever the type role; without one the `Display`, `Title` and `Headline` styles are headings named by
/// the text and the others are labels, as an element's default. `live` is set on whichever node
/// that is, and a text with no name, no live level and a plain style keeps the default.
fn bind_text_semantics(
    cx: &mut BuildCx,
    e: ElementId,
    role: TypeRole,
    live: LiveRegion,
    name: Option<Rc<dyn Fn() -> String>>,
    content: Rc<dyn Fn() -> String>,
) {
    let heading = matches!(
        role,
        TypeRole::Display | TypeRole::Title | TypeRole::Headline
    );
    if let Some(name) = name {
        cx.bind_semantics(e, move || Semantics {
            role: Role::Label,
            label: Some(name()),
            value: Some(content()),
            live,
            ..Semantics::default()
        });
    } else if heading {
        cx.bind_semantics(e, move || Semantics {
            role: Role::Heading,
            label: Some(content()),
            live,
            ..Semantics::default()
        });
    } else if live != LiveRegion::Off {
        cx.bind_semantics(e, move || Semantics {
            role: Role::Label,
            value: Some(content()),
            live,
            ..Semantics::default()
        });
    }
}
