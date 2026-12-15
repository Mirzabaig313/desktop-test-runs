//! Which tree a page shows: one state, two layouts.
//!
//! Each page has a Soft tree and a Glass tree, both views over the gallery's one state. A page's
//! root is [`by_layout`]: one keyed child over the layout, so a switch between the two builds the
//! page once and every value the state holds (the counter, the theme, the tab, the rows) stays.
//! Inside one layout a look change repaints and builds nothing.

use framebind_core::{BuildCx, Direction, ElementId, LayoutStyle, View};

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
