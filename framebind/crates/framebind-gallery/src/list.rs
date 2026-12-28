//! The List page: 10,000 rows in a virtual list with a search, filters, swipe to delete with Undo,
//! and a selection.
//!
//! The state is made in the page's scope, above the layout's switch. The Soft tree here and the
//! Glass tree in `list_glass.rs` share the bar, the swipe and the selection.
//!
//! A screen reader and a keyboard have no long press, so activating a row toggles its selection,
//! and the swipe is a Delete button for them.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BackEvent, BuildCx, Dimension, Direction, EditBuffer, ElementId, LayoutStyle, Memo, Offsets,
    Position, Signal, View, Visual, memo, signal, untrack,
};
use framebind_widgets::{
    ColorRole, ListRow, SPACE, SwipeEdge, SwipeRow, VirtualList, avatar, chip, chip_row, column,
    list_row, list_row_height, search_field, snackbar, snackbar_host, swipe_row, theme_source,
    virtual_list,
};

use crate::layout::{by_layout, page_bar};
use crate::list_data::{self, Filter, ListModel};
use crate::list_glass;
use crate::{Gallery, hide_from_readers};

pub(crate) use crate::list_data::ITEMS_LABEL;

/// A row's height in the default look at `Density::Touch` and font scale 1, in dp. The scene set
/// derives its scroll offsets from it. The page takes the height from the look.
pub(crate) const ROW_HEIGHT: f32 = 68.0;

const SEARCH_PLACEHOLDER: &str = "Search 10,000 rows";

/// The page's state, freed when the page is popped.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ListState {
    pub(crate) model: ListModel,
    pub(crate) search: Signal<EditBuffer>,
    pub(crate) offset: Signal<f32>,
}

#[cfg(test)]
thread_local! {
    /// The state of the page built last, for the tests to drive.
    static PROBE: Cell<Option<ListState>> = const { Cell::new(None) };
}

#[cfg(test)]
pub(crate) fn probe() -> Option<ListState> {
    PROBE.with(Cell::get)
}

pub(crate) fn screen(g: Gallery) -> impl View {
    screen_at(g, signal(0.0))
}

/// [`screen`] scrolled by the caller's `offset`.
pub(crate) fn screen_at(g: Gallery, offset: Signal<f32>) -> impl View {
    let state = ListState {
        model: ListModel::new(),
        search: signal(EditBuffer::new("")),
        offset,
    };
    #[cfg(test)]
    {
        PROBE.with(|probe| probe.set(Some(state)));
        crate::build_counts::bump(crate::build_counts::Tree::List);
    }
    // Above the layout's switch, so a switch keeps the rows, the selection and an open snackbar.
    snackbar_host(by_layout(
        g,
        move |g| tree(g, state),
        move |g| list_glass::screen(g, state.model, state.offset),
    ))
}

fn tree(g: Gallery, s: ListState) -> impl View {
    column((
        bar(g, s.model),
        search_box(s),
        filter_chips(s.model),
        rows(s),
        back_catcher(s.model),
    ))
    .grow(1.0)
}

/// The page's bar. While rows are selected, Back clears the selection first.
pub(crate) fn bar(g: Gallery, model: ListModel) -> impl View {
    let pushed = g.is_pushed();
    let bar = page_bar(g, "List", pushed);
    if !pushed {
        return bar;
    }
    bar.on_back(move || {
        let selecting = model.selecting();
        if selecting {
            model.clear_selection();
        }
        selecting
    })
}

fn search_box(s: ListState) -> impl View {
    let model = s.model;
    column((search_field(s.search)
        .label("Search rows")
        .placeholder(SEARCH_PLACEHOLDER)
        .on_change(move |text| model.set_query(text)),))
    .padding_xy(SPACE.l, SPACE.xs)
}

/// The filter chips. The padding leaves room for a chip's focus ring, so the chips line up with the
/// page's edge.
fn filter_chips(model: ListModel) -> impl View {
    let chips: Vec<_> = Filter::ALL
        .iter()
        .enumerate()
        .map(|(index, filter)| {
            let chosen = memo(move || model.filter_index() == index);
            chip(filter.label())
                .selected(move || chosen.get())
                .on_tap(move || model.choose_filter(index))
        })
        .collect();
    column((chip_row(chips).label("Filter"),)).padding_xy(SPACE.m, 0.0)
}

/// Takes the system's Back while rows are selected, and clears the selection. The handler exists
/// only then, so the navigator handles Back otherwise.
pub(crate) fn back_catcher(model: ListModel) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let slot = cx.element();
        cx.bind_layout(slot, || LayoutStyle {
            position: Position::Absolute,
            width: Dimension::Dp(0.0),
            height: Dimension::Dp(0.0),
            ..LayoutStyle::default()
        });
        cx.bind_children(slot, move |cx| {
            if !model.selecting() {
                return Vec::new();
            }
            let handler = cx.element();
            cx.on_back(handler, signal(true), move |event| {
                if event == BackEvent::Invoked {
                    model.clear_selection();
                }
                true
            });
            vec![handler]
        });
        slot
    }
}

fn rows(s: ListState) -> impl View {
    rows_by_height(s.offset, move |height| {
        #[cfg(test)]
        crate::build_counts::bump(crate::build_counts::Tree::ListRows);
        virtual_list(
            move || s.model.visible_len(),
            height,
            move |index| row(s.model, s.model.visible_at(index)),
        )
        // Keyed by row number, so a row keeps its swipe when one above it goes.
        .key(move |index| s.model.visible_at(index))
        .under_bars()
    })
}

/// A virtual list of two-line rows, built again when the row height changes. The offset is scaled
/// with the height, so the first visible row stays.
pub(crate) fn rows_by_height(
    offset: Signal<f32>,
    list: impl Fn(f32) -> VirtualList + 'static,
) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let source = theme_source(cx);
        let font_scale = cx.env().font_scale;
        let height = memo(move || list_row_height(&source.get(), font_scale.get(), 2));
        let holder = cx.element();
        cx.bind_layout(holder, || LayoutStyle {
            direction: Direction::Column,
            grow: 1.0,
            shrink: 1.0,
            basis: Dimension::Dp(0.0),
            ..LayoutStyle::default()
        });
        let built_at = Rc::new(Cell::new(None::<f32>));
        cx.bind_keyed_children(
            holder,
            move || vec![height.get().to_bits()],
            move |cx, bits| {
                let height = f32::from_bits(*bits);
                if let Some(before) = built_at.replace(Some(height)) {
                    untrack(|| offset.update(|offset| *offset = *offset / before * height));
                }
                list(height).offset(offset).build(cx)
            },
        );
        holder
    }
}

fn row(model: ListModel, id: Option<u32>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let Some(id) = id else {
            // The list shrank, and this row is about to go.
            return cx.element();
        };
        swipe_to_delete(model, id, row_content(model, id)).build(cx)
    }
}

/// `content` with a red backing that a swipe uncovers. A swipe to the end deletes row `id`.
pub(crate) fn swipe_to_delete(model: ListModel, id: u32, content: impl View + 'static) -> SwipeRow {
    swipe_row(content)
        .on_swipe(SwipeEdge::End, move || delete(model, id))
        .button_label(SwipeEdge::End, "Delete")
        .background(SwipeEdge::Start, ColorRole::Danger)
        .background(SwipeEdge::End, ColorRole::Danger)
}

/// Deletes row `id` and offers Undo in a snackbar.
pub(crate) fn delete(model: ListModel, id: u32) {
    if model.delete(id) {
        snackbar(format!("Row {id} deleted"))
            .button("Undo", move || model.restore(id))
            .show();
    }
}

/// The row, with a separator under it.
fn row_content(model: ListModel, id: u32) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let selected = memo(move || model.is_selected(id));
        let source = theme_source(cx);
        let holder = cx.element();
        let content = list_row(list_data::title(id))
            .subtitle(list_data::subtitle(id))
            .value(list_data::time_text(id))
            .leading(avatar(list_data::initials(id)).selected(move || selected.get()))
            // The avatar shows the check.
            .end_check(false);
        let content = build_selectable(cx, model, id, selected, content);
        let line = cx.element();
        cx.set_children(holder, &[content, line]);
        cx.bind_layout(holder, || LayoutStyle {
            direction: Direction::Column,
            ..LayoutStyle::default()
        });
        cx.bind_layout(line, move || LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                bottom: Some(0.0),
                start: Some(SPACE.l),
                end: Some(0.0),
                ..Offsets::default()
            },
            height: Dimension::Dp(source.get().controls.separator_width),
            ..LayoutStyle::default()
        });
        cx.bind_visual(line, move || {
            Visual::default().background(source.get().colors.separator)
        });
        hide_from_readers(cx, line);
        holder
    }
}

/// Builds a row that can be selected: a long press selects it, a tap toggles it while any row is
/// selected, and activating it always toggles it.
pub(crate) fn build_selectable(
    cx: &mut BuildCx,
    model: ListModel,
    id: u32,
    selected: Memo<bool>,
    row: ListRow,
) -> ElementId {
    let content = row
        .selected(move || selected.get())
        .truncate()
        .on_tap(move || {
            if model.selecting() {
                model.toggle(id);
            }
        })
        .build(cx);
    cx.on_activate(content, move || model.toggle(id));
    cx.on_long_press(content, move || model.select(id));
    content
}
