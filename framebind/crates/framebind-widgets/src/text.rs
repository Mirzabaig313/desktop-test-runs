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
    /// `None` is the type role's own weight.
    weight: Option<u16>,
    max_lines: Option<u32>,
    sensitive: bool,
    live: LiveRegion,
    name: Option<Rc<dyn Fn() -> String>>,
}

/// A text, fixed or following signals. [`TypeRole::Body`] in [`ColorRole::OnSurface`] by default.
///
/// Screen readers read it as a label, or as a heading in the `Display`, `Title` and `Headline`
/// styles. [`Text::live`] and [`Text::name`] change that.
///
/// ```
/// use framebind_core::{View, signal};
/// use framebind_widgets::{TypeRole, column, text};
///
/// fn app() -> impl View {
///     let unread = signal(3_u32);
///     column((
///         text("Inbox").style(TypeRole::Title),
///         text(move || format!("{} unread", unread.get())),
///     ))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn text(content: impl Into<TextValue>) -> Text {
    Text::from_value(content.into())
}

impl Text {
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

    /// The text style. [`TypeRole::Body`] by default.
    pub fn style(mut self, role: TypeRole) -> Self {
        self.role = role;
        self
    }

    /// The text colour. [`ColorRole::OnSurface`] by default.
    pub fn color(mut self, role: ColorRole) -> Self {
        self.color = role;
        self
    }

    /// The font weight, in place of the [style](Text::style)'s: 400 is regular and 700 bold, within
    /// 1 to 1000. The user's bold text setting adds to it.
    pub fn weight(mut self, weight: u16) -> Self {
        self.weight = Some(weight);
        self
    }

    /// Cuts the text after `n` lines with an ellipsis.
    pub fn max_lines(mut self, n: u32) -> Self {
        self.max_lines = Some(n);
        self
    }

    /// Marks the text as a secret, such as a recovery code. Its layout and its copy of the text are
    /// wiped when it goes and are never cached, and glass over it is drawn solid.
    ///
    /// Pass such a text as a closure that reads it from where it is kept: a fixed text is not
    /// wiped. Screen readers still read it out. Use a [`secret_field`](fn@crate::secret_field) for
    /// what nobody should hear.
    pub fn sensitive(mut self) -> Self {
        self.sensitive = true;
        self
    }

    /// Whether screen readers announce the text when it changes. [`LiveRegion::Off`] by default.
    pub fn live(mut self, live: LiveRegion) -> Self {
        self.live = live;
        self
    }

    /// A name for screen readers, with the text as its value: "Unread notes" for the text "3". A
    /// text with a name is not a heading.
    pub fn name(mut self, name: impl Into<TextValue>) -> Self {
        self.name = Some(name.into().into_reader());
        self
    }
}

/// Small text in the muted colour, for a line under a title: [`text`] with [`TypeRole::Caption`]
/// and [`ColorRole::OnSurfaceMuted`].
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

/// A text with none of these keeps the element's default semantics, a label.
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
