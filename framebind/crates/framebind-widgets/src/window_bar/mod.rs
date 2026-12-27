//! The window bar: the header bar of a desktop window whose frame the app draws (GNOME, where
//! the compositor draws none).

use std::rc::Rc;

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, IconData, Justify, LayoutStyle,
    Offsets, Position, Role, Semantics, View, Visual, WindowButton, WindowFrame, WindowRequest,
    memo, untrack,
};

use crate::TextValue;
use crate::containers::hidden;
use crate::look::theme_source;
use crate::theme::{SPACE, TypeRole};
use crate::{icon_button, icons, text};

/// How opaque the bar's title and buttons are while the window does not have the keyboard: the
/// backdrop look, as GNOME's header bar dims its labels then. A design value of this widget.
pub const BACKDROP_OPACITY: f32 = 0.55;

/// The maximise button's icon: Lucide's `square`, as GNOME's `window-maximize-symbolic` is a
/// square.
const MAXIMIZE: IconData = IconData::new(
    "square",
    24.0,
    &["M5 3h14a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2z"],
    Some(2.0),
);

/// A window's header bar: see [`window_bar`].
#[must_use]
pub struct WindowBar {
    title: TextValue,
    names: Names,
}

/// What the bar's buttons are named to accessibility services.
#[derive(Clone)]
struct Names {
    minimize: TextValue,
    maximize: TextValue,
    restore: TextValue,
    close: TextValue,
}

/// The header bar of a desktop window whose frame the app draws, as a desktop host says through
/// [`Env::window_frame`](framebind_core::Env::window_frame): it shows only while
/// [`WindowFrame::app_draws_frame`] is true and the window is not full screen, and builds nothing
/// otherwise (on a phone, on Windows, and where the window manager draws the frame).
///
/// It lies over the top of its parent (absolutely placed), as tall as
/// [`Env::safe_area`](framebind_core::Env::safe_area)'s top, which the host sets to the bar's
/// height; so put it last in the app's root, over content that keeps inside the safe area. It
/// shows `title` in the middle and the window's buttons at the sides the desktop's
/// [`ButtonLayout`](framebind_core::ButtonLayout) gives, each only when the window manager offers
/// it: Close, Minimize, and Maximize, named Restore while the window is maximised (US English by default, as GNOME and KDE name them; an app gives its own words with [`WindowBar::close_name`] and the three like it). The bar is a group named by the title. A drag of the
/// bar moves the window, a double click maximises or restores it, and a secondary click opens
/// the window manager's menu ([`BuildCx::window_drag_area`]). While the window does not have the
/// keyboard its title and buttons are dimmed ([`BACKDROP_OPACITY`]), the backdrop look. The
/// colours, the buttons' size and the paddings come from the look, in both densities.
///
/// ```
/// use framebind_core::View;
/// use framebind_widgets::{column, text, window_bar};
///
/// fn app() -> impl View {
///     column((text("Content inside the safe area"), window_bar("Notes")))
/// }
/// # framebind_test::TestApp::new(app);
/// ```
pub fn window_bar(title: impl Into<TextValue>) -> WindowBar {
    WindowBar {
        title: title.into(),
        names: Names {
            minimize: TextValue::from("Minimize"),
            maximize: TextValue::from("Maximize"),
            restore: TextValue::from("Restore"),
            close: TextValue::from("Close"),
        },
    }
}

impl WindowBar {
    /// The Minimise button's name, "Minimize" by default (GNOME's and KDE's US English): an app
    /// gives the word of its own language here, as for the other three names.
    pub fn minimize_name(mut self, name: impl Into<TextValue>) -> Self {
        self.names.minimize = name.into();
        self
    }

    /// The Maximise button's name while the window is not maximised, "Maximize" by default.
    pub fn maximize_name(mut self, name: impl Into<TextValue>) -> Self {
        self.names.maximize = name.into();
        self
    }

    /// The same button's name while the window is maximised, "Restore" by default.
    pub fn restore_name(mut self, name: impl Into<TextValue>) -> Self {
        self.names.restore = name.into();
        self
    }

    /// The Close button's name, "Close" by default.
    pub fn close_name(mut self, name: impl Into<TextValue>) -> Self {
        self.names.close = name.into();
        self
    }
}

/// Whether the bar shows in `frame`.
fn shows(frame: WindowFrame) -> bool {
    frame.app_draws_frame && !frame.fullscreen
}

impl View for WindowBar {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let WindowBar { title, names } = self;
        let names = Rc::new(names);
        let label = title.clone().into_reader();
        let env = cx.env();
        let source = theme_source(cx);
        let frame = env.window_frame;
        let shown = memo(move || shows(frame.get()));
        let activated = memo(move || frame.get().activated);
        let root = cx.element();
        cx.bind_layout(root, move || {
            if !shown.get() {
                return LayoutStyle {
                    position: Position::Absolute,
                    width: Dimension::Dp(0.0),
                    height: Dimension::Dp(0.0),
                    ..LayoutStyle::default()
                };
            }
            LayoutStyle {
                position: Position::Absolute,
                inset: Offsets {
                    top: Some(0.0),
                    start: Some(0.0),
                    end: Some(0.0),
                    bottom: None,
                },
                height: Dimension::Dp(env.safe_area.get().top),
                direction: Direction::Row,
                align_items: Align::Center,
                justify: Justify::SpaceBetween,
                padding: Edges {
                    start: SPACE.s,
                    end: SPACE.s,
                    ..Edges::default()
                },
                ..LayoutStyle::default()
            }
        });
        cx.bind_visual(root, move || {
            if !shown.get() {
                return Visual::default();
            }
            let colors = source.get().colors;
            let fill = if activated.get() {
                colors.surface
            } else {
                colors.background
            };
            Visual::default().background(fill)
        });
        cx.window_drag_area(root);
        // A group named by the title: Role has no header or tool bar.
        cx.bind_semantics(root, move || Semantics {
            role: Role::Group,
            label: shown.get().then(|| label()),
            hidden: !shown.get(),
            ..Semantics::default()
        });
        cx.bind_children(root, move |cx| {
            if !shown.get() {
                return Vec::new();
            }
            let (title, names) = (title.clone(), Rc::clone(&names));
            untrack(|| {
                vec![
                    side(cx, Side::Start, activated, Rc::clone(&names)),
                    title_part(cx, title, activated),
                    side(cx, Side::End, activated, names),
                ]
            })
        });
        root
    }
}

/// A side of the bar.
#[derive(Clone, Copy)]
enum Side {
    Start,
    End,
}

/// The dimming of a part of the bar by the window's `activated` state.
fn dimmed(activated: framebind_core::Memo<bool>) -> Visual {
    let opacity = if activated.get() {
        1.0
    } else {
        BACKDROP_OPACITY
    };
    Visual::default().opacity(opacity)
}

/// The title in the middle of the bar, taking the room between the sides.
fn title_part(
    cx: &mut BuildCx,
    title: TextValue,
    activated: framebind_core::Memo<bool>,
) -> ElementId {
    let holder = cx.element();
    cx.bind_layout(holder, || LayoutStyle {
        grow: 1.0,
        shrink: 1.0,
        justify: Justify::Center,
        align_items: Align::Center,
        ..LayoutStyle::default()
    });
    cx.bind_visual(holder, move || dimmed(activated));
    let label = text(title).style(TypeRole::Title).max_lines(1).build(cx);
    // The bar's group says it.
    cx.bind_semantics(label, hidden);
    cx.set_children(holder, &[label]);
    holder
}

/// The buttons of one side, each slot following the layout and what is offered.
fn side(
    cx: &mut BuildCx,
    which: Side,
    activated: framebind_core::Memo<bool>,
    names: Rc<Names>,
) -> ElementId {
    let env = cx.env();
    let row = cx.element();
    cx.bind_layout(row, || LayoutStyle {
        direction: Direction::Row,
        align_items: Align::Center,
        gap: SPACE.xs,
        shrink: 0.0,
        ..LayoutStyle::default()
    });
    cx.bind_visual(row, move || dimmed(activated));
    let slots: Vec<ElementId> = (0..framebind_core::MAX_SIDE_BUTTONS)
        .map(|i| {
            let names = Rc::clone(&names);
            let shown = memo(move || {
                let frame = env.window_frame.get();
                let buttons = match which {
                    Side::Start => frame.buttons.start,
                    Side::End => frame.buttons.end,
                };
                buttons[i]
                    .filter(|b| frame.offers(*b))
                    .map(|b| (b, b == WindowButton::Maximize && frame.maximized))
            });
            let slot = cx.element();
            cx.bind_children(slot, move |cx| match shown.get() {
                Some((button, restore)) => {
                    vec![untrack(|| window_button(cx, button, restore, &names))]
                }
                None => Vec::new(),
            });
            slot
        })
        .collect();
    cx.set_children(row, &slots);
    row
}

/// One window button: its icon, its name and the request a tap queues.
fn window_button(
    cx: &mut BuildCx,
    button: WindowButton,
    restore: bool,
    names: &Names,
) -> ElementId {
    // Restore: Lucide has no window-restore glyph; `copy`, two overlapping squares, is GNOME's
    // `window-restore-symbolic` in shape.
    let (icon, name, request) = match button {
        WindowButton::Minimize => (icons::MINUS, &names.minimize, WindowRequest::Minimize),
        WindowButton::Maximize if restore => {
            (icons::COPY, &names.restore, WindowRequest::ToggleMaximize)
        }
        WindowButton::Maximize => (MAXIMIZE, &names.maximize, WindowRequest::ToggleMaximize),
        _ => (icons::X, &names.close, WindowRequest::Close),
    };
    let name = name.clone();
    // An empty tap makes the button usable; the window request replaces it.
    let id = icon_button(icon, name).on_tap(|| {}).build(cx);
    cx.window_button(id, request);
    id
}

#[cfg(test)]
mod tests;
