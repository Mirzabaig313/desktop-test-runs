//! Grids: [`virtual_grid`], which builds only the cells near the viewport, and [`grid`](fn@grid),
//! which lays a few children in columns inside a page.
//!
//! The lazy grid is a virtual list whose slots are cells: it shares the list's keyed mount
//! (`list::mount_rows`) and gives it another range and other places (see `cells`).

use std::hash::Hash;
use std::rc::Rc;

use framebind_core::{BuildCx, ElementId, Role, Semantics, Signal, View, signal};

use crate::list::{BuildRow, Mount, MountRows, Slots, mount_rows};
use crate::refresh::Refresh;
use crate::scroll::{InsetSource, scroll_view_over};
use crate::{ContentInset, ScrollBar, ScrollHandle, ScrollPhase};

mod cells;
mod fixed;

pub(crate) use cells::Cells;
use cells::{CellHeight, CellSpec};
pub use fixed::{Grid, grid};

/// The most columns a grid with a fixed count has: [`GridColumns::Fixed`] and
/// [`grid`](fn@grid) take a larger count as this.
pub const MAX_GRID_COLUMNS: u16 = 12;

/// The least width [`GridColumns::Adaptive`] takes for a cell, and the least height of a
/// [square](VirtualGrid::square) one, in dp: a grid squeezed to almost no width would build
/// thousands of cells at once.
const MIN_CELL_DP: f32 = 16.0;

/// How many columns a [`virtual_grid`] has. More ways may come.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum GridColumns {
    /// This many, whatever the width: 1 to [`MAX_GRID_COLUMNS`] (0 is 1, a larger count the
    /// most). The cells share the width.
    Fixed(u16),
    /// As many as fit with each cell at least `min_dp` wide, and at least one. The cells share
    /// the width, so they are as wide or wider. The count follows the width: a wider window has
    /// more columns.
    Adaptive {
        /// The least width of a cell, in dp. Under 16, or not finite, it is 16.
        min_dp: f32,
    },
}

/// A lazy grid: see [`virtual_grid`].
#[must_use]
pub struct VirtualGrid {
    len: Rc<dyn Fn() -> usize>,
    spec: CellSpec,
    cell: BuildRow,
    offset: Option<Signal<f32>>,
    extent: Option<f32>,
    mount: MountRows,
    on_phase: Option<Box<dyn FnMut(ScrollPhase)>>,
    handle: Option<ScrollHandle>,
    scroll_bar: ScrollBar,
    inset: InsetSource,
    refresh: Option<Refresh>,
}

/// A vertical grid of `len()` cells in `columns` columns of equal width, each cell `cell_height`
/// dp tall ([`VirtualGrid::square`] makes it as tall as it is wide), filled row by row. It
/// scrolls, takes the wheel, the keys and a [handle](VirtualGrid::handle), and is sized in its
/// parent as a [`virtual_list`](crate::virtual_list) is.
///
/// It builds whole rows: the ones in the viewport and 4 more on each side. `cell(index)` builds
/// one cell when its row comes near, in its own scope, which is disposed (with everything the
/// cell made) when the row goes out of range again. A cell that stays in range is kept, with its
/// state.
///
/// ```
/// use framebind_widgets::{GridColumns, text, virtual_grid};
///
/// // Square tiles at least 96 dp wide, as many a row as fit, 2 dp apart.
/// let columns = GridColumns::Adaptive { min_dp: 96.0 };
/// let photos = virtual_grid(|| 10_000, columns, 0.0, |i| text(format!("Photo {i}")))
///     .square()
///     .gap(2.0);
/// ```
///
/// - Each cell is laid out in a box of the column's width and the cell's height; taller content
///   overflows into the row below.
/// - **A new width** (a resized window, a sidebar that opens) changes the cells' width, and with
///   [`GridColumns::Adaptive`] the columns. The cells are placed again, not built again, and the
///   cell at the viewport's top stays there, so far as the content's end allows. It stays the one
///   kept until the grid scrolls, so a window dragged wider and back shows what it did. At the
///   start of the grid nothing shifts.
/// - `len` is tracked: when it changes the content height follows, the cells past the new end go,
///   and the offset is clamped. `len() == 0` is an empty grid.
/// - `cell` is called untracked: what it reads does not rebuild cells. A cell whose data changes
///   reads it inside its own bindings.
/// - Cells are keyed by index unless [`VirtualGrid::key`] is set, as a list's rows are.
/// - A `cell_height` below 1 dp (or not finite) is 1 dp. The content is at most
///   [`MAX_DP`](framebind_core::MAX_DP) dp tall, so the rows past that are cut. The grid says so
///   once, as a `GridCellsCut` warning with the count of cells cut
///   ([`App::take_warnings`](framebind_core::App::take_warnings)).
/// - **Keys:** Down and Up go to the cell below and above in the same column, and Left and Right
///   to the one before and after, on from a row's end to the next row. From the row above a last
///   one that is not full, Down goes to the last cell when there is none below. Cells with
///   nothing to focus are passed over: the key scrolls on past those that show, about 8 views of
///   rows at most. With no cell left that way it goes on out of the grid. A cell out of view is scrolled in, built
///   first if it has to be. Tab goes through the cells in their order. A control in a cell that
///   uses an arrow itself (a slider, a text field, a focus group) keeps it.
/// - To accessibility services it is a list of `len()` items, built or not, that pages and tells
///   its scroll position; each built cell is an item with its index.
pub fn virtual_grid<V: View + 'static>(
    len: impl Fn() -> usize + 'static,
    columns: GridColumns,
    cell_height: f32,
    cell: impl Fn(usize) -> V + 'static,
) -> VirtualGrid {
    VirtualGrid {
        len: Rc::new(len),
        spec: CellSpec {
            columns,
            height: CellHeight::Dp(cell_height),
            gap: 0.0,
        },
        cell: Rc::new(move |i, cx| cell(i).build(cx)),
        offset: None,
        extent: None,
        mount: Box::new(|cx, m| mount_rows(cx, m, |i| i)),
        on_phase: None,
        handle: None,
        scroll_bar: ScrollBar::Look,
        inset: InsetSource::None,
        refresh: None,
    }
}

impl VirtualGrid {
    /// Makes each cell as tall as it is wide, in place of `cell_height`. A cell narrower than
    /// 16 dp is still 16 dp tall.
    pub fn square(mut self) -> Self {
        self.spec.height = CellHeight::Square;
        self
    }

    /// Space between the columns and between the rows, in dp; none around the grid. Not finite
    /// or negative: 0. Gaps wider than the grid leave its cells no width.
    pub fn gap(mut self, dp: f32) -> Self {
        self.spec.gap = dp;
        self
    }

    /// Keys the cells by `f(index)` (an item's id) instead of by index, as
    /// [`VirtualList::key`](crate::VirtualList::key) does: a cell's scope, and whatever lives in
    /// it, moves with its item when items are inserted or removed, and the cell is placed at its
    /// item's new column and row without being built again.
    ///
    /// `f` is tracked. Keys must be unique: of cells with equal keys only the first is built.
    /// `cell(index)` is called once, with the index the item had when its cell was built; a cell
    /// that needs its item later keeps the item's id, not the index.
    pub fn key<K: Eq + Hash + Clone + 'static>(mut self, f: impl Fn(usize) -> K + 'static) -> Self {
        self.mount = Box::new(move |cx, m| mount_rows(cx, m, f));
        self
    }

    /// Binds the scroll offset to `s`, both ways, as [`ScrollView::offset`](crate::ScrollView::offset)
    /// does. Where a cell lies depends on the width, so a position kept for later is an index:
    /// go to a cell with a [handle](VirtualGrid::handle).
    pub fn offset(mut self, s: Signal<f32>) -> Self {
        self.offset = Some(s);
        self
    }

    /// Makes the grid `dp` long along its parent's main axis, as
    /// [`ScrollView::extent`](crate::ScrollView::extent) does: for a grid inside a parent
    /// without a definite size.
    pub fn extent(mut self, dp: f32) -> Self {
        self.extent = Some(dp);
        self
    }

    /// Calls `f` with the new [`ScrollPhase`] each time it changes, as
    /// [`ScrollView::on_phase`](crate::ScrollView::on_phase) does.
    pub fn on_phase(mut self, f: impl FnMut(ScrollPhase) + 'static) -> Self {
        self.on_phase = Some(Box::new(f));
        self
    }

    /// Binds `handle` to the grid, as [`ScrollView::handle`](crate::ScrollView::handle) does.
    /// The index of its row calls is a cell's: [`ScrollHandle::jump_to_row`] and
    /// [`ScrollHandle::animate_to_row`] bring the row that holds cell `index` (the last cell when
    /// `index` is past the end) to the top, as near as the range allows. The cell is kept there
    /// when the width changes, until something else scrolls the grid.
    pub fn handle(mut self, handle: ScrollHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Whether the grid draws a scroll bar, as
    /// [`ScrollView::scroll_bar`](crate::ScrollView::scroll_bar) does: by default as the look and
    /// the density say.
    pub fn scroll_bar(mut self, bar: ScrollBar) -> Self {
        self.scroll_bar = bar;
        self
    }

    /// Keeps `inset`'s room above the first row and below the last for bars that float over the
    /// grid, as [`VirtualList::content_inset`](crate::VirtualList::content_inset) does.
    pub fn content_inset(mut self, inset: Signal<ContentInset>) -> Self {
        self.inset = InsetSource::Own(inset);
        self
    }

    /// Takes the inset of the nearest [`bars_inset`](crate::bars_inset) around the grid, as
    /// [`ScrollView::under_bars`](crate::ScrollView::under_bars) does.
    pub fn under_bars(mut self) -> Self {
        self.inset = InsetSource::Bars;
        self
    }

    /// Lets a pull down at the top of the grid refresh it, as
    /// [`ScrollView::refresh`](crate::ScrollView::refresh) does: see [`refresh`](crate::refresh).
    pub fn refresh(mut self, refresh: Refresh) -> Self {
        self.refresh = Some(refresh);
        self
    }
}

impl View for VirtualGrid {
    fn build(self, cx: &mut BuildCx) -> ElementId {
        let VirtualGrid {
            len,
            spec,
            cell,
            offset,
            extent,
            mount,
            on_phase,
            handle,
            scroll_bar,
            inset,
            refresh,
        } = self;
        // Resolved here, where a `bars_inset` around the grid is found.
        let inset = inset.resolve();
        // Made before the view, whose semantics and handle read the cells too.
        let body = cx.element();
        let offset = offset.unwrap_or_else(|| signal(0.0));
        let cells = Rc::new(Cells::new(cx, body, len, spec, offset));
        let (hook, row_call) = (cells.hook(), handle.map(|_| cells.row_calls()));
        let count = Rc::clone(&cells);
        let semantics = move || Semantics {
            role: Role::List,
            set_size: Some(count.count()),
            ..Semantics::default()
        };
        let mut view = scroll_view_over(
            move |cx, viewport, shown| {
                let range = cells.bind_body(cx, body, viewport, (shown, inset));
                let slots = Slots::Cells(cells);
                let row = cell;
                mount(
                    cx,
                    Mount {
                        body,
                        range,
                        row,
                        slots,
                        copied: None,
                    },
                );
                vec![body]
            },
            semantics,
        )
        .offset(offset)
        .scroll_bar(scroll_bar)
        .inset_source(inset.source())
        .scroll_hook(hook);
        if let Some(f) = on_phase {
            view = view.on_phase(f);
        }
        if let (Some(handle), Some(call)) = (handle, row_call) {
            view = view.handle(handle).row_call(call);
        }
        if let Some(refresh) = refresh {
            view = view.refresh(refresh);
        }
        if let Some(dp) = extent {
            view = view.extent(dp);
        }
        view.build(cx)
    }
}

#[cfg(test)]
mod tests;
