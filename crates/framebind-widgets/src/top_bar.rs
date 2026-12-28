use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, IconData, LayoutStyle, View, warn,
};

use crate::containers::{Children, column, row};
use crate::look::theme_source;
use crate::theme::{SPACE, TypeRole};
use crate::{Navigator, TextValue, caption, icon_button, icons, text};

/// The most icon buttons a bar shows.
const MAX_BUTTONS: usize = 2;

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

/// The title row of a screen, for [`Scaffold::top_bar`](crate::Scaffold::top_bar). A long title
/// wraps. Screen readers read it as a heading.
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
    /// Shows a Back button that pops `nav`. It is disabled on the root screen. Screen readers read
    /// it as "Back".
    pub fn back(mut self, nav: Navigator) -> Self {
        self.back = Some(nav);
        self
    }

    /// Calls `f` first when the Back button is pressed. If `f` returns true, the bar does not pop.
    /// Use it for a mode that Back should leave first, such as a selection. It needs
    /// [`TopBar::back`], and the system's Back does not come here.
    pub fn on_back(mut self, f: impl FnMut() -> bool + 'static) -> Self {
        self.on_back = Some(Box::new(f));
        self
    }

    /// A line under the title.
    pub fn subtitle(mut self, s: impl Into<TextValue>) -> Self {
        self.subtitle = Some(s.into());
        self
    }

    /// Draws the title large, as the look's [`Controls::top_bar`](crate::Controls::top_bar) says.
    /// It does not shrink when the screen scrolls: put the bar first in the scrolled content to let
    /// it scroll away.
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }

    /// An icon button at the end of the bar that runs `f` when tapped. `label` is its name for
    /// screen readers. A bar shows two at most, and leaves out the rest with a `TopBarButtonsCut`
    /// warning.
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

fn back_button(nav: Navigator, mut on_back: Option<Box<dyn FnMut() -> bool>>) -> impl View {
    icon_button(icons::ARROW_LEFT, "Back")
        .enabled(nav.can_pop())
        .on_tap(move || {
            if on_back.as_mut().is_some_and(|handle| handle()) {
                return;
            }
            nav.pop();
        })
}

/// The sizes are read in a binding, so a new look or density rebuilds nothing.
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

fn titles(title: TextValue, subtitle: Option<TextValue>, role: TypeRole) -> impl View {
    let mut lines: Vec<Box<dyn View>> = vec![Box::new(text(title).style(role))];
    if let Some(subtitle) = subtitle {
        lines.push(Box::new(caption(subtitle)));
    }
    column(lines).grow(1.0)
}
