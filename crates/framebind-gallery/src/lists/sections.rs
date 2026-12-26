//! The Sections screen: a measured [`virtual_list`] of the List page's 10,000 rows under the hour
//! their time falls in, whose headers stick ([`VirtualList::sticky_rows`]
//! (framebind_widgets::VirtualList::sticky_rows)). An hour holds 8 or 9 rows, so every fling
//! crosses several. The Compose twin draws the same screen from the same fixtures.
//!
//! One tree for both layouts, as the page that opens it.

use framebind_core::{
    Align, BuildCx, Dimension, Direction, Edges, ElementId, LayoutStyle, Role, Semantics, View,
    Visual,
};
use framebind_widgets::{SPACE, caption, column, list_row, theme_source, virtual_list};

use super::data::{
    SectionEntry, is_section_header, section_entry, section_entry_count, section_header_text,
};
use crate::list_data;
use crate::{Gallery, top_bar};

/// The Lists page's row for the screen, and the bar's title.
pub(super) const LABEL: &str = "Sections";
/// The row's line under its label.
pub(super) const SUBTITLE: &str = "10,000 rows under sticky hour headers";

/// What an entry not yet measured counts as, in dp: about a row of two lines, since 8 of 9
/// entries are rows.
const ESTIMATE_DP: f32 = 64.0;
/// The least height of a header, in dp; a larger font makes it taller.
const HEADER_DP: f32 = 32.0;

/// The screen, in its own scope.
pub(super) fn screen(g: Gallery) -> impl View {
    let entries = virtual_list(
        || section_entry_count() as usize,
        ESTIMATE_DP,
        |index| entry(number_of(index)),
    )
    .measured()
    .sticky_rows(|index| is_section_header(number_of(index)))
    .under_bars();
    column((top_bar(g, LABEL), entries)).grow(1.0)
}

fn number_of(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// Entry `index`: an hour's header, or a row of the List page.
fn entry(index: u32) -> Box<dyn View> {
    match section_entry(index) {
        Some(SectionEntry::Header { day, hour }) => {
            Box::new(header(section_header_text(day, hour)))
        }
        Some(SectionEntry::Row(id)) => {
            Box::new(list_row(list_data::title(id)).subtitle(list_data::subtitle(id)))
        }
        None => Box::new(column(Vec::<Box<dyn View>>::new())),
    }
}

/// An hour's header: its text in caption type on the page's background, which covers the rows
/// that scroll under it. A heading to accessibility services.
fn header(words: String) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let source = theme_source(cx);
        let shown = words.clone();
        let label = caption(move || shown.clone()).build(cx);
        let line = cx.element();
        cx.set_children(line, &[label]);
        cx.bind_layout(line, || LayoutStyle {
            direction: Direction::Row,
            align_items: Align::Center,
            min_height: Dimension::Dp(HEADER_DP),
            padding: Edges {
                start: SPACE.l,
                end: SPACE.l,
                ..Edges::default()
            },
            ..LayoutStyle::default()
        });
        cx.bind_visual(line, move || {
            Visual::default().background(source.get().colors.background)
        });
        cx.bind_semantics(line, move || Semantics {
            role: Role::Heading,
            label: Some(words.clone()),
            ..Semantics::default()
        });
        line
    }
}
