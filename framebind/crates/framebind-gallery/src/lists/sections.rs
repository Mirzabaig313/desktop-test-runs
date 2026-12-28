//! The Sections screen: the List page's rows in a measured [`virtual_list`], under sticky headers
//! for the hour of their time.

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

pub(super) const LABEL: &str = "Sections";
pub(super) const SUBTITLE: &str = "10,000 rows under sticky hour headers";

/// The height in dp that an entry counts as until it is measured. Most entries are two-line rows.
const ESTIMATE_DP: f32 = 64.0;
/// A header's least height in dp. A larger font makes it taller.
const HEADER_DP: f32 = 32.0;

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

/// An hour's header, a heading for screen readers. Its background covers the rows that scroll under
/// it.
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
