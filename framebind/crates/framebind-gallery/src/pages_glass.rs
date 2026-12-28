//! The Pages page in the Glass layout.

use framebind_core::View;
use framebind_widgets::top_bar;

use crate::Gallery;
use crate::home::room_below;
use crate::home_glass::pages_section;
use crate::layout::scrolling_title_page;

pub(crate) fn screen(g: Gallery) -> impl View {
    #[cfg(test)]
    crate::build_counts::bump(crate::build_counts::Tree::PagesGlass);
    scrolling_title_page(
        top_bar("Pages").large(),
        (pages_section(g), room_below()),
        None,
    )
}
