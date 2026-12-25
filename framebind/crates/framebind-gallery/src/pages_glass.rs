//! The Pages page, the Glass tree: the large title in the content, so it scrolls away with it,
//! over one inset group of the eleven pages, each row as on the Glass home screen (its tile, its
//! title, its count as its value where `Page::count` has one, List's and Plugins', a chevron).
//!
//! It is a view only: the rows are the Glass home screen's Pages group, over `Page`'s table.

use framebind_core::View;
use framebind_widgets::{SPACE, column, scroll_view, top_bar};

use crate::Gallery;
use crate::home::room_below;
use crate::home_glass::pages_section;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    /// How many times this thread built the Glass Pages page.
    static BUILDS: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(Cell::get)
}

/// The Glass Pages page.
pub(crate) fn screen(g: Gallery) -> impl View {
    #[cfg(test)]
    BUILDS.with(|builds| builds.set(builds.get() + 1));
    column((scroll_view((column((
        top_bar("Pages").large(),
        column((pages_section(g), room_below()))
            .gap(SPACE.m)
            .padding_xy(SPACE.l, 0.0),
    )),))
    .under_bars(),))
    .grow(1.0)
}
