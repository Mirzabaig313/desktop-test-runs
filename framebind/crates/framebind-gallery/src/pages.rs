//! The Pages page, the Pages tab's root. Its root shows the Soft tree here or the Glass tree
//! (`pages_glass.rs`), by the gallery's layout. The Soft tree: a large title over the eleven pages
//! as one grouped list, each row as on the home screen.

use framebind_core::View;
use framebind_widgets::{SPACE, column, scroll_view, top_bar};

use crate::Gallery;
use crate::home::{pages_section, room_below};
use crate::layout::by_layout;
use crate::pages_glass;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    /// How many times this thread built the Pages page's Soft tree.
    static BUILDS: Cell<u32> = const { Cell::new(0) };
}

/// How many times this thread built the Pages page, in either layout.
#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(Cell::get) + pages_glass::builds()
}

/// The page, in the layout the gallery shows.
pub(crate) fn screen(g: Gallery) -> impl View {
    by_layout(g, tree, pages_glass::screen)
}

fn tree(g: Gallery) -> impl View {
    #[cfg(test)]
    BUILDS.with(|builds| builds.set(builds.get() + 1));
    column((
        top_bar("Pages").large(),
        scroll_view((column((pages_section(g), room_below()))
            .gap(SPACE.m)
            .padding_xy(SPACE.l, 0.0),))
        .under_bars(),
    ))
    .grow(1.0)
}
