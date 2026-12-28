//! The List page in the Glass layout: the rows left after the deletes, in inset groups under time
//! headers. The state and the row behaviour are those of `list.rs`; this layout has no search and
//! no filter.
//!
//! A virtual list has one row height, so a header takes a row's height, with its label at the
//! bottom.

use framebind_core::{
    BuildCx, Dimension, Direction, Edges, ElementId, Justify, LayoutStyle, Offsets, Position, Role,
    Semantics, Signal, View, Visual, memo,
};
use framebind_widgets::{
    ColorRole, MaterialRole, SPACE, TypeRole, avatar, column, list_row, text, theme_source,
    virtual_list,
};

use crate::list;
use crate::list_data::{self, Entry, ListModel, TimeSection};
use crate::{Gallery, hide_from_readers};

/// A header label's inset from its group in dp, as in `list_section`.
const HEADER_INSET_DP: f32 = 4.0;
/// The space in dp under a header's label, as in `list_section`.
const HEADER_GAP_DP: f32 = 8.0;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    /// The scroll offset of the tree built last, for the tests to drive.
    static PROBE: Cell<Option<Signal<f32>>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn probe() -> Option<Signal<f32>> {
    PROBE.with(Cell::get)
}

pub(crate) fn screen(g: Gallery, model: ListModel, offset: Signal<f32>) -> impl View {
    #[cfg(test)]
    {
        PROBE.with(|probe| probe.set(Some(offset)));
        crate::build_counts::bump(crate::build_counts::Tree::ListGlass);
    }
    column((
        list::bar(g, model),
        list::rows_by_height(offset, move |height| {
            #[cfg(test)]
            crate::build_counts::bump(crate::build_counts::Tree::ListGlassRows);
            virtual_list(
                move || model.grouped_len(),
                height,
                move |index| entry(model, model.grouped_at(index)),
            )
            .key(move |index| model.grouped_at(index).map(Entry::key))
            .under_bars()
        }),
        list::back_catcher(model),
    ))
    .grow(1.0)
}

fn entry(model: ListModel, entry: Option<Entry>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        match entry {
            Some(Entry::Header(section)) => header(cx, section),
            Some(Entry::Row(id)) => grouped_row(cx, model, id),
            // The list shrank, and this entry is about to go.
            None => cx.element(),
        }
    }
}

/// A section's label at the bottom of a row's height. It is a heading for screen readers.
fn header(cx: &mut BuildCx, section: TimeSection) -> ElementId {
    let slot = cx.element();
    let label = text(section.label())
        .style(TypeRole::Caption)
        .color(ColorRole::OnSurfaceMuted)
        .build(cx);
    let drawn = cx.element();
    cx.set_children(drawn, &[label]);
    cx.set_children(slot, &[drawn]);
    cx.bind_layout(slot, || LayoutStyle {
        direction: Direction::Column,
        justify: Justify::End,
        grow: 1.0,
        padding: Edges {
            start: SPACE.l + HEADER_INSET_DP,
            end: SPACE.l + HEADER_INSET_DP,
            bottom: HEADER_GAP_DP,
            ..Edges::default()
        },
        ..LayoutStyle::default()
    });
    cx.bind_semantics(slot, move || Semantics {
        role: Role::Heading,
        label: Some(section.label().to_owned()),
        ..Semantics::default()
    });
    hide_from_readers(cx, drawn);
    slot
}

/// A row as a piece of its section's card: rounded corners on the first and the last row, and a
/// separator above every other. The place is read in the bindings, so a row that stays after a
/// delete takes its new shape.
fn grouped_row(cx: &mut BuildCx, model: ListModel, id: u32) -> ElementId {
    let source = theme_source(cx);
    let place = memo(move || model.place_in_section(id));
    let outer = cx.element();
    let piece = cx.element();
    let content = list::swipe_to_delete(model, id, row_content(model, id)).build(cx);
    let line = cx.element();
    cx.set_children(outer, &[piece]);
    cx.set_children(piece, &[content, line]);
    cx.bind_layout(outer, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        padding: Edges {
            start: SPACE.l,
            end: SPACE.l,
            ..Edges::default()
        },
        ..LayoutStyle::default()
    });
    cx.bind_layout(piece, || LayoutStyle {
        direction: Direction::Column,
        grow: 1.0,
        ..LayoutStyle::default()
    });
    cx.bind_visual(piece, move || {
        let theme = source.get();
        let (first, last) = place.get();
        let edge = theme.levels.card.radius;
        let (top, bottom) = (
            if first { edge } else { 0.0 },
            if last { edge } else { 0.0 },
        );
        Visual::default()
            .background(theme.materials.get(MaterialRole::Card).fill(&theme.colors))
            .radii([top, top, bottom, bottom])
            .clip(true)
    });
    cx.bind_layout(line, move || {
        let theme = source.get();
        let list = theme.controls.list;
        LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                top: Some(0.0),
                start: Some(list.row_padding + list.avatar_size + list.leading_gap),
                end: Some(0.0),
                ..Offsets::default()
            },
            height: Dimension::Dp(theme.controls.separator_width),
            ..LayoutStyle::default()
        }
    });
    cx.bind_visual(line, move || {
        let shown = !place.get().0;
        Visual::default().background(shown.then(|| source.get().colors.separator))
    });
    hide_from_readers(cx, line);
    outer
}

fn row_content(model: ListModel, id: u32) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let selected = memo(move || model.is_selected(id));
        let row = list_row(list_data::title(id))
            .subtitle(list_data::subtitle(id))
            .value(list_data::time_text(id))
            .leading(avatar(list_data::initials(id)));
        list::build_selectable(cx, model, id, selected, row)
    }
}
