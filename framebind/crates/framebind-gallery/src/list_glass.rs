//! The List page, the Glass tree: the top bar with its plain Back and the title, then the rows in
//! inset groups under time headers ("Today", "Earlier today", "Yesterday", "Older"), 10,000 rows
//! and the headers in one virtual list. A row is an avatar, a title, a subtitle and a time; a
//! swipe to the right deletes it and the snackbar's Undo puts it back; a long press selects it,
//! with the check at its end.
//!
//! It is a view only. The rows, the deletes and the selection are the page's [`ListModel`], made
//! in `list.rs` outside the layout's switch and read by the Soft tree too; the bar, the
//! selection's handling, the swipe and the list's rebuild on a height change are `list.rs`'s
//! functions. The filter and the search the Soft tree sets are kept and not shown: this tree reads
//! the rows left after the deletes. Its scroll offset is the page's too, so the lab's S1 frames
//! open it where they ask, and a layout switch lands on whatever entry that offset reaches here.
//! Left out, because they cannot be drawn: the thumbnails (images; the avatar stands in),
//! and the glass circles around Back, the two buttons at the top right and the search circle
//! (they need the glass pass).
//!
//! The virtual list takes one row height, so a header is a row tall, its label at the bottom of
//! its slot. To accessibility services a header is a heading named by its label, inside one of
//! the list's items: the list counts its headers among its items.

use framebind_core::{
    BuildCx, Dimension, Direction, Edges, ElementId, Justify, LayoutStyle, Offsets, Position, Role,
    Semantics, Signal, View, Visual, memo,
};
use framebind_widgets::{
    ColorRole, MaterialRole, SPACE, TypeRole, avatar, column, list_row, text, theme_source,
    virtual_list,
};

use crate::Gallery;
use crate::list;
use crate::list_data::{self, Entry, ListModel, TimeSection};

/// How far a header's label sits in from its group's edge, in dp: the twin of `list_section`'s
/// label inset in `framebind-widgets`, so the headers here line up with a grouped list's.
const HEADER_INSET_DP: f32 = 4.0;
/// The space between a header's label and the group under it, in dp: the twin of
/// `list_section`'s gap under its label.
const HEADER_GAP_DP: f32 = 8.0;

#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    /// The scroll offset of the Glass List built last, for the tests to drive.
    static PROBE: Cell<Option<Signal<f32>>> = const { Cell::new(None) };
    /// How many times this thread built the tree, and how many times its list.
    static BUILDS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

#[cfg(test)]
pub(crate) fn probe() -> Option<Signal<f32>> {
    PROBE.with(Cell::get)
}

/// How many times this thread built the Glass List tree.
#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(|builds| builds.get().0)
}

/// How many times this thread built the Glass List's virtual list.
#[cfg(test)]
pub(crate) fn list_builds() -> u32 {
    BUILDS.with(|builds| builds.get().1)
}

/// The Glass List tree over the page's `model`, scrolled by the page's `offset`.
pub(crate) fn screen(g: Gallery, model: ListModel, offset: Signal<f32>) -> impl View {
    #[cfg(test)]
    {
        PROBE.with(|probe| probe.set(Some(offset)));
        BUILDS.with(|builds| builds.set((builds.get().0 + 1, builds.get().1)));
    }
    column((
        list::bar(g, model),
        list::rows_by_height(offset, move |height| {
            #[cfg(test)]
            BUILDS.with(|builds| builds.set((builds.get().0, builds.get().1 + 1)));
            virtual_list(
                move || model.grouped_len(),
                height,
                move |index| entry(model, model.grouped_at(index)),
            )
            // A row keeps its number's key and a header its section's, so a delete above moves
            // them with their entries.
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
            // The list shrank under an entry about to go.
            None => cx.element(),
        }
    }
}

/// A section's header: its label in the caption type, muted, at the bottom of a row-tall slot.
/// A heading named by the label; the drawn text is not read again.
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
    cx.bind_semantics(drawn, || Semantics {
        hidden: true,
        ..Semantics::default()
    });
    slot
}

/// A row as a piece of its section's inset group: the card fill, the group's corners on the
/// section's first and last row, and a separator above every row but the first that starts at
/// the text. The place is read in the bindings, so a row kept across a delete follows it.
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
    cx.bind_semantics(line, || Semantics {
        hidden: true,
        ..Semantics::default()
    });
    outer
}

/// The row itself: the avatar, the title, the subtitle and the time; selected, it draws the
/// accent tint and the check at its end, and the avatar stays at rest.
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
