//! The List page. Its root shows the Soft tree here or the Glass tree (`list_glass.rs`), by the
//! gallery's layout. The Soft tree: a top bar, a search field, four filter chips and 10,000 rows
//! in a virtual list. A row is an avatar, a title, a subtitle and a time; a swipe to the right
//! deletes it and the snackbar's Undo puts it back. A long press selects a row, and while any row
//! is selected a tap toggles a row and Back clears the selection before it goes back.
//!
//! The rows, the filter and the search, the deletes and the selection are [`ListModel`]'s, made in
//! the page's scope, outside the layout's switch; each tree only reads and calls them, and both
//! build their bar, their rows' selection, their swipe and their list from the functions here, so
//! neither writes any of it again.
//!
//! To accessibility services each row is a list item named by its title, with its subtitle and
//! time as its value and whether it is selected, and a Delete button for the swipe. A click, and
//! Enter or Space, toggles the row's selection: core has no long-press action to offer.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{
    BackEvent, BuildCx, Dimension, Direction, EditBuffer, ElementId, LayoutStyle, Memo, Offsets,
    Position, Signal, View, Visual, memo, signal, untrack,
};
use framebind_widgets::{
    ColorRole, ListRow, SPACE, SwipeEdge, SwipeRow, VirtualList, avatar, chip, chip_row, column,
    list_row, list_row_height, search_field, snackbar, snackbar_host, swipe_row, theme_source,
    top_bar, virtual_list,
};

use crate::Gallery;
use crate::layout::by_layout;
use crate::list_data::{self, Filter, ListModel};
use crate::list_glass;

pub(crate) use crate::list_data::ITEMS_LABEL;

/// A row's height in the default look at `Touch` with no font scale, in dp: what
/// [`list_row_height`] gives for a row of two lines. The scene set's scroll offsets are made
/// from it; the page itself takes the height from the look and the font scale.
pub(crate) const ROW_HEIGHT: f32 = 68.0;

/// The placeholder of the search field.
const SEARCH_PLACEHOLDER: &str = "Search 10,000 rows";

/// The page's state, made in its scope (so popping the page frees it).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ListState {
    pub(crate) model: ListModel,
    pub(crate) search: Signal<EditBuffer>,
    pub(crate) offset: Signal<f32>,
}

#[cfg(test)]
thread_local! {
    /// The state of the List page built last, for the tests to drive.
    static PROBE: Cell<Option<ListState>> = const { Cell::new(None) };
    /// How many times this thread built the page, and how many times its list of rows.
    static BUILDS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

#[cfg(test)]
pub(crate) fn probe() -> Option<ListState> {
    PROBE.with(Cell::get)
}

/// How many times this thread built the page.
#[cfg(test)]
pub(crate) fn builds() -> u32 {
    BUILDS.with(|builds| builds.get().0)
}

/// How many times this thread built the list of rows: once for the page, and again when the row
/// height changes.
#[cfg(test)]
pub(crate) fn list_builds() -> u32 {
    BUILDS.with(|builds| builds.get().1)
}

/// Runs in the screen's own scope (see [`Navigator::push`](framebind_widgets::Navigator::push)).
pub(crate) fn screen(g: Gallery) -> impl View {
    screen_at(g, signal(0.0))
}

/// [`screen`] with its scroll offset in `offset`, which the caller owns: the lab page sets it
/// to the scene set's frames before it pushes the page.
pub(crate) fn screen_at(g: Gallery, offset: Signal<f32>) -> impl View {
    let state = ListState {
        model: ListModel::new(),
        search: signal(EditBuffer::new("")),
        offset,
    };
    #[cfg(test)]
    {
        PROBE.with(|probe| probe.set(Some(state)));
        BUILDS.with(|builds| builds.set((builds.get().0 + 1, builds.get().1)));
    }
    // The state and the snackbar host sit outside the layout's switch, so a switch keeps the
    // rows, the selection and a snackbar on screen.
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

/// The top bar: a large title where the page is a root of the sidebar form, else the standard bar with
/// Back. While a row is selected its Back arrow clears the selection, as system Back does
/// (see [`back_catcher`]); the next press pops.
pub(crate) fn bar(g: Gallery, model: ListModel) -> impl View {
    let bar = top_bar("List");
    if !g.is_pushed() {
        return bar.large();
    }
    bar.back(g.nav).on_back(move || {
        let selecting = model.selecting();
        if selecting {
            model.clear_selection();
        }
        selecting
    })
}

/// The search field. The tab bar goes while the keyboard it brings up is shown.
fn search_box(s: ListState) -> impl View {
    let model = s.model;
    column((search_field(s.search)
        .label("Search rows")
        .placeholder(SEARCH_PLACEHOLDER)
        .on_change(move |text| model.set_query(text)),))
    .padding_xy(SPACE.l, SPACE.xs)
}

/// The chips: one chosen of [`Filter::ALL`]. A chip lines up with the page's edge once the room
/// its focus ring takes inside the row is counted.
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

/// An element that takes system Back while a row is selected and clears the selection; it exists
/// only then, so the navigator's own handler is the one used otherwise. Only the end of a gesture
/// acts, and the rest of it is taken too.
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

/// The virtual list, built again when a row's height changes (the font scale, the density) with
/// the first visible row kept.
fn rows(s: ListState) -> impl View {
    rows_by_height(s.offset, move |height| {
        #[cfg(test)]
        BUILDS.with(|builds| builds.set((builds.get().0, builds.get().1 + 1)));
        virtual_list(
            move || s.model.visible_len(),
            height,
            move |index| row(s.model, s.model.visible_at(index)),
        )
        // Rows are keyed by number, so a row (and a swipe in motion in it) moves with its
        // number when one above it is deleted or a filter takes rows out.
        .key(move |index| s.model.visible_at(index))
        .under_bars()
    })
}

/// A holder of the list `list(height)` makes, with `offset` as its scroll offset, for rows of two
/// lines: built again when the row height changes (the font scale, the density), with the offset
/// scaled by new over old height so the first visible row stays. A recolouring look builds
/// nothing.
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

/// A row: its content slides over a Danger-coloured backing, so a swipe shows red behind it. The
/// swipe row paints the backing only where the moved content uncovers it, towards either edge
/// (towards the start the content only resists, and the red still shows).
fn row(model: ListModel, id: Option<u32>) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let Some(id) = id else {
            // The list shrank under a row about to go.
            return cx.element();
        };
        swipe_to_delete(model, id, row_content(model, id)).build(cx)
    }
}

/// `content` over a Danger-coloured backing that a swipe uncovers; a swipe to the end deletes row
/// `id` ([`delete`]), and to accessibility services it is a Delete button beside the row.
pub(crate) fn swipe_to_delete(model: ListModel, id: u32, content: impl View + 'static) -> SwipeRow {
    swipe_row(content)
        .on_swipe(SwipeEdge::End, move || delete(model, id))
        .button_label(SwipeEdge::End, "Delete")
        .background(SwipeEdge::Start, ColorRole::Danger)
        .background(SwipeEdge::End, ColorRole::Danger)
}

/// Deletes row `id` and says so in a snackbar whose Undo puts it back. The snackbar is announced
/// to accessibility services as it shows.
pub(crate) fn delete(model: ListModel, id: u32) {
    if model.delete(id) {
        snackbar(format!("Row {id} deleted"))
            .button("Undo", move || model.restore(id))
            .show();
    }
}

/// The row with the line under it. A long press selects the row; a tap toggles it while a row is
/// selected. A click, and Enter or Space, toggles it always: they have no long press.
fn row_content(model: ListModel, id: u32) -> impl View {
    move |cx: &mut BuildCx| -> ElementId {
        let selected = memo(move || model.is_selected(id));
        let source = theme_source(cx);
        let holder = cx.element();
        let content = list_row(list_data::title(id))
            .subtitle(list_data::subtitle(id))
            .value(list_data::time_text(id))
            .leading(avatar(list_data::initials(id)).selected(move || selected.get()))
            // The avatar's check says the row is selected: no second check at the row's end.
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
        cx.bind_semantics(line, || framebind_core::Semantics {
            hidden: true,
            ..framebind_core::Semantics::default()
        });
        holder
    }
}

/// Builds `row` (row `id` of `model`) as a row that can be selected, cut to one line a text so it
/// fits a virtual list's height. A long press selects it; a tap toggles it while a row is
/// selected; a click, and Enter or Space, toggle it always, since they have no long press.
/// `selected` is a memo of the row's selection, which the caller may read for its own parts.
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
