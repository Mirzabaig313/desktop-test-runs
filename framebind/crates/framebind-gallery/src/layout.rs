//! Which tree a page shows: one state, two layouts.
//!
//! Each page has a Soft tree and a Glass tree, both views over the gallery's one state. A page's
//! root is [`by_layout`]: one keyed child over the layout, so a switch between the two builds the
//! page once and every value the state holds (the counter, the theme, the tab, the rows) stays.
//! Inside one layout a look change repaints and builds nothing.
//!
//! The page frames both layouts share are here too: [`fixed_bar_page`] (a bar above the scroll
//! view, the Soft pages' and the Glass pushed pages') and [`scrolling_title_page`] (a large title
//! inside the scroll view, the Glass tab roots'). Each takes the bar or title built, so a page's
//! title stays written in the page's own file. Every page's bar is [`page_bar`]: the framework's
//! standard bar with Back on a pushed page, the large title on a root.

use framebind_core::{BuildCx, Direction, ElementId, LayoutStyle, Signal, View};
use framebind_widgets::{
    Children, Flex, SPACE, ScrollView, TopBar, column, scroll_view, show_when, top_bar,
};

use crate::Gallery;

/// The layout the gallery's pages are built in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Layout {
    /// The Soft layout: the Soft mock-ups' pages.
    #[default]
    Soft,
    /// The Glass layout: the Glass mock-ups' pages.
    Glass,
}

/// A page's root: `soft` builds the page for [`Layout::Soft`] and `glass` for [`Layout::Glass`],
/// each from the gallery's one state. Switching the layout builds the page again once.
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

/// A page's top bar. Pushed, it is the standard bar with Back ([`TopBar::back`]), which pops the
/// page; on a root (a tab's, or the sidebar form's) it is the large title, as there is nothing to
/// go back to. Every page's bar is made here, so a pushed page has the same bar on every page.
pub(crate) fn page_bar(g: Gallery, title: &'static str, pushed: bool) -> TopBar {
    let bar = top_bar(title);
    if pushed { bar.back(g.nav) } else { bar.large() }
}

/// A page's content: `body`'s cards or groups `SPACE.m` apart, a page margin in from each side.
pub(crate) fn page_column<C: Children + 'static>(body: C) -> Flex {
    column(body).gap(SPACE.m).padding_xy(SPACE.l, 0.0)
}

/// A scroll view of `content`, bound to `offset` when one is given.
fn scrolled<V: View + 'static>(content: V, offset: Option<Signal<f32>>) -> ScrollView {
    // The pages scroll under the bars the shell floats over them (`tab_form`).
    let scroll = scroll_view((content,)).under_bars();
    match offset {
        Some(offset) => scroll.offset(offset),
        None => scroll,
    }
}

/// A scroll view of `body` in a [`page_column`], bound to `offset` when one is given.
pub(crate) fn page_scroll<C: Children + 'static>(
    body: C,
    offset: Option<Signal<f32>>,
) -> ScrollView {
    scrolled(page_column(body), offset)
}

/// A page whose `bar` stays put above a [`page_scroll`] of `body`.
pub(crate) fn fixed_bar_page<B: View + 'static, C: Children + 'static>(
    bar: B,
    body: C,
    offset: Option<Signal<f32>>,
) -> Flex {
    column((bar, page_scroll(body, offset))).grow(1.0)
}

/// The room for a page, in dp between the top system bar and the keyboard, under which
/// [`roomy_bar`]'s bar goes.
const MIN_BAR_ROOM_DP: f32 = 240.0;

/// The bar `make` gives, for a page with text fields: it goes while the keyboard is up and leaves
/// the page little room (a phone on its side), so the field being typed in shows. Back still
/// closes the keyboard, which brings the bar back.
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

/// A page whose large `title` is the first thing in the scroll view, over `body` in a
/// [`page_column`], so the title scrolls away with the content.
pub(crate) fn scrolling_title_page<T: View + 'static, C: Children + 'static>(
    title: T,
    body: C,
    offset: Option<Signal<f32>>,
) -> Flex {
    column((scrolled(column((title, page_column(body))), offset),)).grow(1.0)
}
