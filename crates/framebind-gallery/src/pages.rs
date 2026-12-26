//! The Pages page, the Pages tab's root. Its root shows the Soft tree here or the Glass tree
//! (`pages_glass.rs`), by the gallery's layout. The Soft tree: a large title over the twelve pages
//! as one grouped list, each row as on the home screen.

use framebind_core::View;
use framebind_widgets::top_bar;

use crate::Gallery;
use crate::home::{pages_section, room_below};
use crate::layout::{by_layout, fixed_bar_page};
use crate::pages_glass;

/// The page, in the layout the gallery shows.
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
