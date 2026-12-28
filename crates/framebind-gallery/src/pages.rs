//! The Pages page, the root of the Pages tab: the home screen's list of pages under a large title.

use framebind_core::View;
use framebind_widgets::top_bar;

use crate::Gallery;
use crate::home::{pages_section, room_below};
use crate::layout::{by_layout, fixed_bar_page};
use crate::pages_glass;

pub(crate) fn screen(g: Gallery) -> impl View {
    by_layout(g, tree, pages_glass::screen)
}

fn tree(g: Gallery) -> impl View {
    #[cfg(test)]
    crate::build_counts::bump(crate::build_counts::Tree::Pages);
    fixed_bar_page(
        top_bar("Pages").large(),
        (pages_section(g), room_below()),
        None,
    )
}
