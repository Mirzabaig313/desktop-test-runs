//! The scaffold: the frame of one screen, a bar above a body.

use framebind_core::{BuildCx, ElementId, Signal, View};

use crate::containers::{Children, Flex, column};
use crate::scroll::scroll_view;
use crate::snackbar::snackbar_host;
use crate::theme::SPACE;

/// A screen's frame: see [`scaffold`].
pub struct Scaffold {
    body: Flex,
    bar: Option<Box<dyn View>>,
    scroll: bool,
    offset: Option<Signal<f32>>,
    overlays: Vec<Box<dyn View>>,
    snackbars: bool,
}

/// The frame of one screen: a column that grows to fill its parent, with an optional bar at the
/// top ([`Scaffold::top_bar`]), the `body` under it, and any overlays after them
/// ([`Scaffold::overlay`]).
///
/// Without [`Scaffold::scroll`] the body is a column that fills the room under the bar, with no
/// padding and no gap: the shape of a list screen, whose list scrolls itself. With it the body
/// is a column in a scroll view, padded [`SPACE.l`](SPACE) on every side with its children
/// [`SPACE.m`](SPACE) apart, and the scroll view keeps a focused field's caret above the
/// keyboard.
///
/// It paints nothing, has no accessibility node of its own, and adds no safe-area padding: put
/// [`Flex::safe_area`] and a background on the app's root, once, and the scaffold fills what
/// is left. A scaffold in a root without them draws under the system bars and the keyboard.
pub fn scaffold<C: Children + 'static>(body: C) -> Scaffold {
    Scaffold {
        body: column(body),
        bar: None,
        scroll: false,
        offset: None,
        overlays: Vec::new(),
        snackbars: false,
    }
}

impl Scaffold {
    /// The bar above the body, any view: a [`top_bar`](crate::top_bar()) or the app's own bar.
    /// It keeps its own height and does not scroll with a scrolled body. A later call replaces
    /// the earlier bar.
    pub fn top_bar(mut self, bar: impl View + 'static) -> Self {
        self.bar = Some(Box::new(bar));
        self
    }

    /// Puts the body in a scroll view, in a column padded [`SPACE.l`](SPACE) with its children
    /// [`SPACE.m`](SPACE) apart, for a form that is taller than the screen or than what the
    /// keyboard leaves. The scroll view takes the inset of a [`bars_inset`](crate::bars_inset)
    /// around the scaffold ([`ScrollView::under_bars`](crate::ScrollView::under_bars)).
    pub fn scroll(mut self) -> Self {
        self.scroll = true;
        self
    }

    /// Binds the scrolled body's offset to `s`, both ways, as [`ScrollView::offset`]. It does
    /// nothing without [`scroll`](Self::scroll).
    ///
    /// [`ScrollView::offset`]: crate::ScrollView::offset
    pub fn offset(mut self, s: Signal<f32>) -> Self {
        self.offset = Some(s);
        self
    }

    /// Adds a view after the body, outside the scroll view: a [`dialog`](crate::dialog()), whose
    /// scrim then covers the bar and the body, since a dialog covers the box it is built in. Each
    /// call adds one view, in order.
    pub fn overlay(mut self, v: impl View + 'static) -> Self {
        self.overlays.push(Box::new(v));
        self
    }

    /// Wraps the screen in a [`snackbar_host`], so [`show_snackbar`](crate::show_snackbar) shows
    /// its message on this screen.
    pub fn snackbars(mut self) -> Self {
        self.snackbars = true;
        self
    }
}

impl View for Scaffold {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let Scaffold {
            body,
            bar,
            scroll,
            offset,
            overlays,
            snackbars,
        } = self;
        let body: Box<dyn View> = if scroll {
            // Under the bars an app floats over its pages (`bars_inset`).
            let view = scroll_view((body.padding(SPACE.l).gap(SPACE.m),)).under_bars();
            Box::new(match offset {
                Some(shown) => view.offset(shown),
                None => view,
            })
        } else {
            Box::new(body.grow(1.0))
        };
        let mut parts: Vec<Box<dyn View>> = Vec::with_capacity(2 + overlays.len());
        parts.extend(bar);
        parts.push(body);
        parts.extend(overlays);
        let screen = column(parts).grow(1.0);
        if snackbars {
            snackbar_host(screen).build(cx)
        } else {
            screen.build(cx)
        }
    }
}
