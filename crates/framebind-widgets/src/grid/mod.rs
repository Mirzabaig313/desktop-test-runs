//! Grids: [`virtual_grid`], which builds only the cells near the viewport, and [`grid`](fn@grid),
//! which lays out a few children inside a page.
//!
//! The virtual grid shares the list's keyed mount (`list::mount_rows`) and places its slots as
//! cells (see `cells`).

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

/// The most columns of a grid with a fixed count.
pub const MAX_GRID_COLUMNS: u16 = 12;

/// The least size of a cell, in dp. A grid squeezed to almost no width would otherwise build
/// thousands of cells.
const MIN_CELL_DP: f32 = 16.0;

/// How many columns a [`virtual_grid`] has.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum GridColumns {
    /// This many, from 1 to [`MAX_GRID_COLUMNS`]. Other values are brought into that range.
    Fixed(u16),
    /// As many as fit with each cell at least `min_dp` wide, and at least one. The count follows
    /// the grid's width, and the cells share the width that is left.
    Adaptive {
        /// The least width of a cell, in dp. At least 16.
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

/// A vertical grid of `len()` cells that builds only the rows in the viewport and 4 more on each
/// side. It scrolls and is sized in its parent as a [`virtual_list`](crate::virtual_list) is.
///
/// `cell(index)` builds one cell when its row comes near. The cell is dropped, with its state, when
/// the row goes out of that range. Each cell is as wide as its column and `cell_height` dp tall, or
/// as tall as it is wide with [`VirtualGrid::square`].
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
/// - Taller content overflows into the row below.
/// - When the width changes the cells are placed again and not rebuilt, and the cell at the top of
///   the viewport stays there.
/// - `len` is tracked. `cell` is not: a cell whose data changes reads it inside its own bindings.
/// - Cells are keyed by index unless [`VirtualGrid::key`] is set.
/// - The content is at most [`MAX_DP`](framebind_core::MAX_DP) dp tall. The rows past that are cut,
///   with one `GridCellsCut` warning ([`App::take_warnings`](framebind_core::App::take_warnings)).
/// - The arrow keys move between the cells, and pass over cells with nothing to focus for about 8
///   views of rows at most. Tab goes through the cells in order.
/// - Screen readers get a list of `len()` items, where each built cell is an item with its index.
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
    /// Makes each cell as tall as it is wide, in place of `cell_height`. A cell is at least 16 dp
    /// tall.
    pub fn square(mut self) -> Self {
        self.spec.height = CellHeight::Square;
        self
    }

    /// The space between the columns and between the rows, in dp. There is none around the grid.
    pub fn gap(mut self, dp: f32) -> Self {
        self.spec.gap = dp;
        self
    }

    /// Keys the cells by `f(index)`, such as an item's id, and not by index. A cell then keeps its
    /// state when items are inserted or removed, and moves with its item.
    ///
    /// `f` is tracked. Keys must be unique: of cells with equal keys only the first is built.
    /// `cell(index)` is called once per cell, with the index at that time, so a cell that needs its
    /// item later must keep the item's id.
    pub fn key<K: Eq + Hash + Clone + 'static>(mut self, f: impl Fn(usize) -> K + 'static) -> Self {
        self.mount = Box::new(move |cx, m| mount_rows(cx, m, f));
        self
    }

    /// Binds the scroll offset to `s`, both ways. Where a cell lies depends on the width, so use a
    /// [handle](VirtualGrid::handle) to go to a cell.
    pub fn offset(mut self, s: Signal<f32>) -> Self {
        self.offset = Some(s);
        self
    }

    /// The grid's length along its parent's main axis, in dp. For a parent without a definite size.
    pub fn extent(mut self, dp: f32) -> Self {
        self.extent = Some(dp);
        self
    }

    /// Calls `f` with the new [`ScrollPhase`] each time it changes.
    pub fn on_phase(mut self, f: impl FnMut(ScrollPhase) + 'static) -> Self {
        self.on_phase = Some(Box::new(f));
        self
    }

    /// Binds `handle` to the grid. [`ScrollHandle::jump_to_row`] and
    /// [`ScrollHandle::animate_to_row`] take the index of a cell and bring its row to the top. The
    /// cell stays there when the width changes, until the grid is scrolled.
    pub fn handle(mut self, handle: ScrollHandle) -> Self {
        self.handle = Some(handle);
        self
    }

    /// Whether the grid draws a scroll bar. By default the look and the density decide.
    pub fn scroll_bar(mut self, bar: ScrollBar) -> Self {
        self.scroll_bar = bar;
        self
    }

    /// Keeps room above the first row and below the last for bars that float over the grid, as
    /// [`VirtualList::content_inset`](crate::VirtualList::content_inset) does.
    pub fn content_inset(mut self, inset: Signal<ContentInset>) -> Self {
        self.inset = InsetSource::Own(inset);
        self
    }

    /// Takes the inset of the nearest [`bars_inset`](crate::bars_inset) around the grid.
    pub fn under_bars(mut self) -> Self {
        self.inset = InsetSource::Bars;
        self
    }

    /// Lets a pull down at the top refresh the grid. See [`refresh`](crate::refresh).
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
        // Here, where a `bars_inset` around the grid is found.
        let inset = inset.resolve();
        // Before the view, whose semantics and handle read the cells too.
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
