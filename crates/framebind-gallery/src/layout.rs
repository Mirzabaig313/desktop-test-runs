//! The two layouts of a page, and the page frames they share.
//!
//! A page with two layouts has a tree for each over one state, so a switch rebuilds the page and
//! keeps its values.

use framebind_core::{BuildCx, Direction, ElementId, LayoutStyle, Signal, View};
use framebind_widgets::{
    Children, Flex, SPACE, ScrollView, TopBar, column, scroll_view, show_when, top_bar,
};

use crate::Gallery;

/// The layout the gallery's pages are built in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Layout {
    /// Cards under a fixed bar.
    #[default]
    Soft,
    /// Inset groups under a title that scrolls with the content.
    Glass,
}

/// A page's root, which builds the tree of the current layout.
pub(crate) fn by_layout<S: View + 'static, G: View + 'static>(
    g: Gallery,
    soft: impl Fn(Gallery) -> S + 'static,
    glass: impl Fn(Gallery) -> G + 'static,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let root = cx.element();
        cx.bind_layout(root, || LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            ..LayoutStyle::default()
        });
        let layout = g.navigation.layout;
        cx.bind_keyed_children(
            root,
            move || vec![layout.get()],
            move |cx, shown| match shown {
                Layout::Soft => soft(g).build(cx),
                Layout::Glass => glass(g).build(cx),
            },
        );
        root
    }
}

/// A page's top bar: with Back on a pushed page, with the large title on a root.
pub(crate) fn page_bar(g: Gallery, title: &'static str, pushed: bool) -> TopBar {
    let bar = top_bar(title);
    if pushed { bar.back(g.nav) } else { bar.large() }
}

/// `body` with a page's gaps and side margins.
pub(crate) fn page_column<C: Children + 'static>(body: C) -> Flex {
    column(body).gap(SPACE.m).padding_xy(SPACE.l, 0.0)
}

fn scrolled<V: View + 'static>(content: V, offset: Option<Signal<f32>>) -> ScrollView {
    // The shell floats its bars over the page.
    let scroll = scroll_view((content,)).under_bars();
    match offset {
        Some(offset) => scroll.offset(offset),
        None => scroll,
    }
}

pub(crate) fn page_scroll<C: Children + 'static>(
    body: C,
    offset: Option<Signal<f32>>,
) -> ScrollView {
    scrolled(page_column(body), offset)
}

/// A page whose `bar` stays above the scrolling `body`.
pub(crate) fn fixed_bar_page<B: View + 'static, C: Children + 'static>(
    bar: B,
    body: C,
    offset: Option<Signal<f32>>,
) -> Flex {
    column((bar, page_scroll(body, offset))).grow(1.0)
}

/// The height in dp between the top system bar and the keyboard below which a [`roomy_bar`] goes.
const MIN_BAR_ROOM_DP: f32 = 240.0;

/// A bar that hides while the keyboard leaves the page little room, as on a phone on its side, so
/// the field being typed in stays in view.
pub(crate) fn roomy_bar<B: View + 'static>(make: impl Fn() -> B + 'static) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let env = cx.env();
        let (window, safe, keyboard) = (env.window_size, env.safe_area, env.keyboard_inset);
        let has_room = move || {
            let keyboard = keyboard.get();
            keyboard <= 0.0 || window.get().height - safe.get().top - keyboard >= MIN_BAR_ROOM_DP
        };
        show_when(has_room, make).build(cx)
    }
}

/// A page whose large `title` scrolls away with `body`.
pub(crate) fn scrolling_title_page<T: View + 'static, C: Children + 'static>(
    title: T,
    body: C,
    offset: Option<Signal<f32>>,
) -> Flex {
    column((scrolled(column((title, page_column(body))), offset),)).grow(1.0)
}
