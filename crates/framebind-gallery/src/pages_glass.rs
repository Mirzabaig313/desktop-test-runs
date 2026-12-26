//! The Pages page, the Glass tree: the large title in the content, so it scrolls away with it,
//! over one inset group of the twelve pages, each row as on the Glass home screen (its tile, its
//! title, its count as its value where `Page::count` has one, List's and Plugins', a chevron).
//!
//! It is a view only: the rows are the Glass home screen's Pages group, over `Page`'s table.

use framebind_core::View;
use framebind_widgets::top_bar;

use crate::Gallery;
use crate::home::room_below;
use crate::home_glass::pages_section;
use crate::layout::scrolling_title_page;

/// The Glass Pages page.
pub(crate) fn screen(g: Gallery) -> impl View {
    #[cfg(test)]
    crate::build_counts::bump(crate::build_counts::Tree::PagesGlass);
    scrolling_title_page(
        top_bar("Pages").large(),
        (pages_section(g), room_below()),
        None,
    )
}
