//! The top bar: the title row of a screen.

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, IconData, LayoutStyle, View, warn,
};

use crate::containers::{Children, column, row};
use crate::look::theme_source;
use crate::theme::{ColorRole, SPACE, TypeRole};
use crate::{Navigator, TextValue, icon_button, icons, text};

/// The most icon buttons a bar shows; the rest are left out with a `TopBarButtonsCut` warning.
const MAX_BUTTONS: usize = 2;

/// An icon button at the end of the bar.
struct BarButton {
    icon: IconData,
    label: TextValue,
    on_tap: Box<dyn FnMut()>,
}

/// A screen's top bar: see [`top_bar`].
#[must_use]
pub struct TopBar {
    title: TextValue,
    subtitle: Option<TextValue>,
    back: Option<Navigator>,
    on_back: Option<Box<dyn FnMut() -> bool>>,
    buttons: Vec<BarButton>,
    large: bool,
}

/// The title row of a screen, for [`Scaffold::top_bar`](crate::Scaffold::top_bar): the `title`
/// in `Headline` type, which accessibility services read as a heading.
///
/// A row centred on the cross axis with its parts [`SPACE.m`](SPACE) apart, padded
/// [`SPACE.l`](SPACE) at the sides and [`SPACE.s`](SPACE) above and below, so the Back
/// button (48 dp at `Touch` in the default look) starts at the edge a body padded `SPACE.l` starts at (its 24 dp arrow sits 12 dp
/// further in, as Material's navigation icon does). The title takes the room between the
/// buttons and wraps when it is long. Keyboard order is Back, then the icon buttons in the order
/// given; the title is not a stop.
pub fn top_bar(title: impl Into<TextValue>) -> TopBar {
    TopBar {
        title: title.into(),
        subtitle: None,
        back: None,
        on_back: None,
        buttons: Vec::new(),
        large: false,
    }
}

impl TopBar {
    /// Shows a Back button at the start, an arrow icon button named "Back", that pops `nav`.
    /// It is disabled while `nav` shows its root screen, which has nothing to pop to, and
    /// enabled again once a screen is pushed ([`Navigator::can_pop`]).
    pub fn back(mut self, nav: Navigator) -> Self {
        self.back = Some(nav);
        self
    }

    /// Asks `f` first when the Back button is pressed (tapped, clicked by an accessibility
    /// service, or activated with Enter or Space). `f` returns whether it handled the press: on
    /// `true` the bar does not pop, on `false` it pops as it always does. For a screen with a mode
    /// that Back leaves before the screen does, such as a selection. It does nothing without
    /// [`TopBar::back`], which makes the button; the system Back gesture is not routed here.
    pub fn on_back(mut self, f: impl FnMut() -> bool + 'static) -> Self {
        self.on_back = Some(Box::new(f));
        self
    }

    /// A line under the title, in `Caption` type and the `OnSurfaceMuted` colour.
    pub fn subtitle(mut self, s: impl Into<TextValue>) -> Self {
        self.subtitle = Some(s.into());
        self
    }

    /// Draws the title large: in `Display` type, in a bar at least
    /// [`TopBarStyle::large_height`](crate::TopBarStyle::large_height) tall, `title_inset` dp from
    /// the edge, with the subtitle and the buttons as in the standard form. The look's
    /// [`Controls::top_bar`](crate::Controls::top_bar) sets the sizes, so a look or density
    /// change resizes the bar with no rebuild. The title does not collapse when a screen
    /// scrolls: a page that wants it to scroll away puts the bar first in its scroll content.
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }

    /// An icon button at the end of the bar, named `label`, that runs `f` when it is tapped,
    /// clicked by an accessibility service or activated with Enter or Space. A bar shows at most
    /// two: the third and later are left out, and each call that is left out counts 1 in a
    /// `TopBarButtonsCut` warning for the host's log.
    pub fn icon_button(
        mut self,
        icon: IconData,
        label: impl Into<TextValue>,
        f: impl FnMut() + 'static,
    ) -> Self {
        self.buttons.push(BarButton {
            icon,
            label: label.into(),
            on_tap: Box::new(f),
        });
        self
    }
}

impl View for TopBar {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let TopBar {
            title,
            subtitle,
            back,
            on_back,
            buttons,
            large,
        } = self;
        if buttons.len() > MAX_BUTTONS {
            warn("TopBarButtonsCut", (buttons.len() - MAX_BUTTONS) as u64);
        }
        let mut parts: Vec<Box<dyn View>> = Vec::with_capacity(2 + MAX_BUTTONS);
        if let Some(nav) = back {
            parts.push(Box::new(back_button(nav, on_back)));
        }
        let role = if large {
            TypeRole::Display
        } else {
            TypeRole::Headline
        };
        parts.push(Box::new(titles(title, subtitle, role)));
        for button in buttons.into_iter().take(MAX_BUTTONS) {
            parts.push(Box::new(
                icon_button(button.icon, button.label).on_tap(button.on_tap),
            ));
        }
        if large {
            return build_large(cx, parts);
        }
        row(parts)
            .align(Align::Center)
            .gap(SPACE.m)
            .padding_xy(SPACE.l, SPACE.s)
            .build(cx)
    }
}

/// The Back button: it pops `nav` unless `on_back` handles the press first.
fn back_button(nav: Navigator, on_back: Option<Box<dyn FnMut() -> bool>>) -> impl View {
    let mut on_back = on_back;
    icon_button(icons::ARROW_LEFT, "Back")
        .enabled(nav.can_pop())
        .on_tap(move || {
            if on_back.as_mut().is_some_and(|handle| handle()) {
                return;
            }
            nav.pop();
        })
}

/// The large form's row: the look's inset from the edge, at least the look's large height, and
/// both read in a binding so a look or density change lays it out again and rebuilds nothing.
fn build_large(cx: &mut BuildCx, parts: Vec<Box<dyn View>>) -> ElementId {
    let source = theme_source(cx);
    let root = cx.element();
    let kids = parts.build_all(cx);
    cx.set_children(root, &kids);
    cx.bind_layout(root, move || {
        let style = source.get().controls.top_bar;
        LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            gap: SPACE.m,
            padding: Edges {
                top: SPACE.xs,
                end: SPACE.m,
                bottom: SPACE.xs,
                start: style.title_inset,
            },
            min_height: Dimension::Dp(style.large_height),
            ..LayoutStyle::default()
        }
    });
    root
}

/// The title in `role` with the subtitle under it, taking the room the buttons leave.
fn titles(title: TextValue, subtitle: Option<TextValue>, role: TypeRole) -> impl View {
    let mut lines: Vec<Box<dyn View>> = vec![Box::new(text(title).style(role))];
    if let Some(subtitle) = subtitle {
        lines.push(Box::new(
            text(subtitle)
                .style(TypeRole::Caption)
                .color(ColorRole::OnSurfaceMuted),
        ));
    }
    column(lines).grow(1.0)
}
