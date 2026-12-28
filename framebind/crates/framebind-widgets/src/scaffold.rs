//! The scaffold: a bar above a body.

use framebind_core::{BuildCx, ElementId, Signal, View};

use crate::containers::{Children, Flex, column};
use crate::scroll::scroll_view;
use crate::snackbar::snackbar_host;
use crate::theme::SPACE;

/// A screen's frame: see [`scaffold`].
#[must_use]
pub struct Scaffold {
    body: Flex,
    bar: Option<Box<dyn View>>,
    scroll: bool,
    offset: Option<Signal<f32>>,
    overlays: Vec<Box<dyn View>>,
    snackbars: bool,
}

/// The frame of a screen: a column that fills its parent, with an optional
/// [bar](Scaffold::top_bar), the `body` and any [overlays](Scaffold::overlay).
///
/// The body fills the room under the bar, without padding, which suits a list that scrolls itself.
/// For a form use [`Scaffold::scroll`].
///
/// It adds no background and no safe-area padding. Put both on the app's root, once, with
/// [`Flex::safe_area`], or the screen is drawn under the system bars.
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
    /// The bar above the body, such as a [`top_bar`](crate::top_bar()). It does not scroll with the
    /// body.
    pub fn top_bar(mut self, bar: impl View + 'static) -> Self {
        self.bar = Some(Box::new(bar));
        self
    }

    /// Puts the body in a scroll view, padded by [`SPACE.l`](SPACE) with its children
    /// [`SPACE.m`](SPACE) apart. The keyboard does not cover the focused field. The scroll view
    /// takes the inset of a [`bars_inset`](crate::bars_inset) around the scaffold.
    pub fn scroll(mut self) -> Self {
        self.scroll = true;
        self
    }

    /// Binds the offset of a [scrolled](Self::scroll) body to `s`, both ways, as
    /// [`ScrollView::offset`](crate::ScrollView::offset) does.
    pub fn offset(mut self, s: Signal<f32>) -> Self {
        self.offset = Some(s);
        self
    }

    /// Adds a view after the body and outside the scroll view, such as a
    /// [`dialog`](crate::dialog()).
    pub fn overlay(mut self, v: impl View + 'static) -> Self {
        self.overlays.push(Box::new(v));
        self
    }

    /// Wraps the screen in a [`snackbar_host`], for [`show_snackbar`](crate::show_snackbar).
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
