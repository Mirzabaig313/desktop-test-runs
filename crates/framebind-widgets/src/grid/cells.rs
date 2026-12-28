//! Where the cells of a virtual grid sit, which of them are built, and what a change of its width
//! keeps in view.
//!
//! A new width can change the columns and the cells' height, so the same offset would show other
//! cells. The grid therefore notes the cell at the viewport's top whenever it scrolls
//! ([`Cells::note`]). When the geometry changes, it builds the cells around the place where that
//! cell goes, and an effect moves the view there ([`Cells::keep_top_cell`]). The cell stays noted
//! until the grid is scrolled, so a window that is dragged wider and back shows what it did before.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, FocusTo, Key, LayoutFrame, LayoutStyle, MAX_DP, Memo, Offsets,
    Position, Signal, effect, memo, move_focus, move_focus_or_else, on_cleanup, signal, warn,
};

use super::{GridColumns, MAX_GRID_COLUMNS, MIN_CELL_DP};
use crate::ContentInset;
use crate::list::{MIN_ROW_HEIGHT, visible_range};
use crate::scroll::{Inset, LastMove, RowCall, ScrollHook, finite};

/// How many views of rows an arrow key searches for a cell to focus. All of them are built in one
/// flush, so a grid of blank cells must not hold up the frame.
const MAX_LOOK_SCROLLS: usize = 8;

#[derive(Clone, Copy)]
pub(super) enum CellHeight {
    Dp(f32),
    Square,
}

#[derive(Clone, Copy)]
pub(super) struct CellSpec {
    pub(super) columns: GridColumns,
    pub(super) height: CellHeight,
    pub(super) gap: f32,
}

impl CellSpec {
    /// The cells in a content box `width` dp wide.
    fn at(self, width: f32) -> Geometry {
        let width = finite(width).max(0.0);
        let gap = finite(self.gap).max(0.0);
        let columns = match self.columns {
            GridColumns::Fixed(n) => n.clamp(1, MAX_GRID_COLUMNS),
            GridColumns::Adaptive { min_dp } => {
                let min = finite(min_dp).max(MIN_CELL_DP);
                // `as` saturates, and a width of 0 gives 0.
                (((width + gap) / (min + gap)).floor() as u16).max(1)
            }
        };
        let gaps = f32::from(columns - 1) * gap;
        let cell_width = ((width - gaps) / f32::from(columns)).max(0.0);
        let cell_height = match self.height {
            CellHeight::Dp(dp) => finite(dp).clamp(MIN_ROW_HEIGHT, MAX_DP),
            CellHeight::Square => cell_width.max(MIN_CELL_DP),
        };
        Geometry {
            columns: usize::from(columns),
            cell_width,
            cell_height,
            gap,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    columns: usize,
    cell_width: f32,
    cell_height: f32,
    gap: f32,
}

impl Geometry {
    /// From the top of one row to the top of the next.
    fn stride(self) -> f32 {
        self.cell_height + self.gap
    }

    fn top(self, cell: usize) -> f32 {
        (cell / self.columns) as f32 * self.stride()
    }

    fn length(self, cells: usize) -> f32 {
        let rows = cells.div_ceil(self.columns);
        (rows as f32 * self.stride() - self.gap).max(0.0)
    }

    /// With the bars' `room` at both ends, as the view lays its content out.
    fn length_with(self, cells: usize, room: ContentInset) -> f32 {
        (self.length(cells) + room.start() + room.end()).min(MAX_DP)
    }

    fn max_cells(self) -> usize {
        let rows = ((MAX_DP + self.gap) / self.stride()).floor() as usize;
        rows.saturating_mul(self.columns)
    }

    fn slot(self, cell: usize) -> LayoutStyle {
        let column = (cell % self.columns) as f32;
        LayoutStyle {
            position: Position::Absolute,
            inset: Offsets {
                top: Some(self.top(cell)),
                start: Some(column * (self.cell_width + self.gap)),
                ..Offsets::default()
            },
            width: Dimension::Dp(self.cell_width),
            height: Dimension::Dp(self.cell_height),
            ..LayoutStyle::default()
        }
    }
}

#[derive(Clone, Copy)]
struct TopCell {
    cell: usize,
    /// How far the viewport's top is into that row and its gap, 0 to 1.
    into: f64,
    offset: f32,
}

type BuiltCell = (Signal<usize>, ElementId);

pub(crate) struct Cells {
    len: Rc<dyn Fn() -> usize>,
    /// Gives the width.
    body: Signal<LayoutFrame>,
    geometry: Memo<Geometry>,
    hook: ScrollHook,
    /// The geometry that the scroll offset belongs to. When it differs from the current one, the
    /// view has still to be moved.
    placed: Cell<Option<Geometry>>,
    top_cell: Cell<Option<TopCell>>,
    /// The cell of the last row call. It counts until something else scrolls.
    called: Cell<Option<usize>>,
    warned: Cell<bool>,
    /// An arrow key writes it to bring in a cell that is not built.
    offset: Signal<f32>,
    built: RefCell<Vec<BuiltCell>>,
}

impl Cells {
    /// Until the content box `body` has a width, the cells are laid out for the window's.
    pub(super) fn new(
        cx: &mut BuildCx,
        body: ElementId,
        len: Rc<dyn Fn() -> usize>,
        spec: CellSpec,
        offset: Signal<f32>,
    ) -> Cells {
        let body = cx.frame_signal(body);
        let window = cx.env().window_size;
        let geometry = memo(move || {
            let laid_out = body.get().w;
            spec.at(if laid_out > 0.0 {
                laid_out
            } else {
                window.get().width
            })
        });
        Cells {
            len,
            body,
            geometry,
            hook: ScrollHook::default(),
            placed: Cell::new(None),
            top_cell: Cell::new(None),
            called: Cell::new(None),
            warned: Cell::new(false),
            offset,
            built: RefCell::default(),
        }
    }

    /// The view binds it, and a new width moves the view through it.
    pub(super) fn hook(&self) -> ScrollHook {
        self.hook.clone()
    }

    /// Whether the geometry comes from the laid-out box and not from the window.
    fn laid_out(&self) -> bool {
        self.body.get_untracked().w > 0.0
    }

    /// How many cells the grid holds (tracked), without those past [`MAX_DP`]. The first cut is a
    /// warning and no assert, since a wider window can bring the cells back.
    pub(super) fn count(&self) -> usize {
        let len = (self.len)();
        let held = len.min(self.geometry.get().max_cells());
        if held < len && self.laid_out() && !self.warned.replace(true) {
            warn("GridCellsCut", (len - held) as u64);
        }
        held
    }

    /// Lays out the content box and keeps the cell at the top of `viewport` when the width changes.
    /// Returns the range of cells to build at the offset `shown`.
    pub(super) fn bind_body(
        self: &Rc<Self>,
        cx: &mut BuildCx,
        body: ElementId,
        viewport: ElementId,
        (shown, inset): (Signal<f32>, Inset),
    ) -> Memo<(usize, usize)> {
        let cells = Rc::clone(self);
        cx.bind_layout(body, move || LayoutStyle {
            height: Dimension::Dp(cells.geometry.get().length(cells.count())),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        let cells = Rc::clone(self);
        let (again, seen) = (signal(0_u32), Cell::new(None));
        effect(move || {
            let geometry = cells.geometry.get();
            again.get();
            match seen.replace(Some(geometry)) {
                // One round after the change. In the round of the change the view's sizes still
                // hold the old content's length and would clamp the new offset to it.
                Some(before) if before == geometry => cells.keep_top_cell(geometry, inset),
                Some(_) => again.update(|n| *n = n.wrapping_add(1)),
                None => {}
            }
        });
        let viewport = cx.frame_signal(viewport);
        let cells = Rc::clone(self);
        cx.on_arrow_key(body, move |key, slot| {
            let room = inset.get();
            let view = viewport.get().h - room.start() - room.end();
            cells.arrow(key, (body, slot), view)
        });
        let cells = Rc::clone(self);
        memo(move || cells.range(shown.get(), viewport.get().h, inset))
    }

    /// The cells to build (tracked). It also notes the cell at the top, which writes no signal and
    /// gives the same result when done twice.
    fn range(&self, shown: f32, viewport: f32, inset: Inset) -> (usize, usize) {
        let (geometry, count) = (self.geometry.get(), self.count());
        let room = inset.get();
        let offset = if self.placed.get().is_none_or(|placed| placed == geometry) {
            self.placed.set(Some(geometry));
            self.note(geometry, shown, count);
            shown
        } else {
            let length = geometry.length_with(count, room);
            let end = (length - finite(viewport)).max(0.0);
            self.kept_offset(geometry, shown).clamp(0.0, end)
        };
        let rows = count.div_ceil(geometry.columns);
        let (first, end) = visible_range(offset - room.start(), viewport, geometry.stride(), rows);
        let end = (end * geometry.columns).min(count);
        ((first * geometry.columns).min(end), end)
    }

    /// Notes the cell at the top, unless it was noted at this offset before.
    fn note(&self, geometry: Geometry, offset: f32, count: usize) {
        let same = |top: TopCell| top.offset.to_bits() == offset.to_bits();
        if !self.laid_out() || self.top_cell.get().is_some_and(same) {
            return;
        }
        let Some(last) = count.checked_sub(1) else {
            self.top_cell.set(None);
            return;
        };
        let rows = f64::from(finite(offset).max(0.0)) / f64::from(geometry.stride());
        let row = (rows as usize).min(last / geometry.columns);
        self.top_cell.set(Some(TopCell {
            cell: row * geometry.columns,
            into: (rows - row as f64).min(1.0),
            offset,
        }));
    }

    /// The cell of the last row call, while the view is still where that call sent it.
    fn called_cell(&self) -> Option<usize> {
        let called = self.called.get()?;
        (self.hook.last_move() == LastMove::RowCall).then_some(called)
    }

    /// The offset that shows in `geometry` what the offset `now` showed before.
    fn kept_offset(&self, geometry: Geometry, now: f32) -> f32 {
        if let Some(called) = self.called_cell().filter(|_| !self.hook.moves_by_itself()) {
            return geometry.top(called);
        }
        match self.top_cell.get() {
            Some(top) if top.offset > 0.0 => {
                let row = (top.cell / geometry.columns) as f64;
                ((row + top.into) * f64::from(geometry.stride())) as f32
            }
            _ => now,
        }
    }

    /// Moves the view so that its top cell stays there in `geometry`. A running drag, fling or
    /// animated scroll goes on from there.
    fn keep_top_cell(&self, geometry: Geometry, inset: Inset) {
        if self.placed.replace(Some(geometry)) == Some(geometry) {
            return;
        }
        let Some(offset) = self.hook.offset() else {
            return;
        };
        let count = self.count();
        let by = self.kept_offset(geometry, offset) - offset;
        let called = self.called_cell().map(|cell| geometry.top(cell));
        if by != 0.0 || called.is_some() {
            let length = geometry.length_with(count, inset.get());
            self.hook.correct(by, length, called);
        }
        let now = self.hook.offset().unwrap_or(offset);
        match self.top_cell.get() {
            Some(top) => self.top_cell.set(Some(TopCell { offset: now, ..top })),
            None => self.note(geometry, now, count),
        }
    }

    /// The top of the row that holds a cell. The index is clamped to the last cell.
    pub(super) fn row_calls(self: &Rc<Self>) -> RowCall {
        let cells = Rc::clone(self);
        Box::new(move |index| {
            let cell = index.min(cells.count().checked_sub(1)?);
            cells.called.set(Some(cell));
            Some(cells.geometry.get().top(cell))
        })
    }

    /// `at` is the signal of the cell's index.
    pub(crate) fn bind_slot(self: &Rc<Self>, cx: &mut BuildCx, slot: ElementId, at: Signal<usize>) {
        let cells = Rc::clone(self);
        cx.bind_layout(slot, move || cells.geometry.get().slot(at.get()));
        self.built.borrow_mut().push((at, slot));
        let cells = Rc::clone(self);
        on_cleanup(move || cells.built.borrow_mut().retain(|&(_, built)| built != slot));
    }

    fn slot_of(&self, index: usize) -> Option<ElementId> {
        let built = self.built.borrow();
        let found = built.iter().find(|(at, _)| at.get_untracked() == index);
        found.map(|&(_, slot)| slot)
    }

    /// Handles an arrow key while the focus is in the cell of `slot`, and returns whether the grid
    /// takes it. `view` is the part of the viewport that the bars leave free, in dp.
    fn arrow(self: &Rc<Self>, key: Key, (body, slot): (ElementId, ElementId), view: f32) -> bool {
        let index = {
            let built = self.built.borrow();
            let found = built.iter().find(|(_, built)| *built == slot);
            found.map(|(at, _)| at.get_untracked())
        };
        let Some(index) = index else {
            return false;
        };
        let look = Look {
            key,
            body,
            view,
            from: index,
            next: self.step(key, index),
            offset: self.offset.try_get_untracked(),
            scrolls: 0,
        };
        let within = match key {
            Key::Right if look.next.is_some() => FocusTo::NextIn(body),
            Key::Left if look.next.is_some() => FocusTo::PreviousIn(body),
            Key::Up | Key::Down => {
                self.look(look);
                return true;
            }
            _ => return false,
        };
        // This finds a built cell at once, and before it the other controls of the focused cell.
        let cells = Rc::clone(self);
        move_focus_or_else(within, move || cells.look(look));
        true
    }

    /// The cell an arrow goes to from `cell`, or `None` out of the grid. Down from the row above
    /// the last goes to the last cell when the column has none there.
    fn step(&self, key: Key, cell: usize) -> Option<usize> {
        let last = self.count().checked_sub(1)?;
        let columns = self.geometry.get().columns;
        match key {
            Key::Right => (cell < last).then_some(cell + 1),
            Key::Left => cell.checked_sub(1),
            Key::Up => cell.checked_sub(columns),
            _ if cell / columns < last / columns => Some((cell + columns).min(last)),
            _ => None,
        }
    }

    /// Focuses the first control in the built cells from `look.next` on. Without one it scrolls the
    /// next cells in and looks again. After the last cell, or [`MAX_LOOK_SCROLLS`] tries, the key
    /// leaves the grid.
    fn look(self: &Rc<Self>, mut look: Look) {
        // The grid may be gone since the key.
        if !self.body.is_alive() {
            return;
        }
        let mut slots = Vec::new();
        while let Some((cell, slot)) = look.next.and_then(|c| Some((c, self.slot_of(c)?))) {
            slots.push(slot);
            look.next = self.step(look.key, cell);
        }
        let cells = Rc::clone(self);
        move_focus_or_else(FocusTo::FirstIn(slots), move || match look.next {
            Some(cell) if look.scrolls < MAX_LOOK_SCROLLS => {
                cells.bring_in(cell, &look);
                look.scrolls += 1;
                // No cell matches an empty list, so this runs again once the new cells are built.
                let again = Rc::clone(&cells);
                move_focus_or_else(FocusTo::FirstIn(Vec::new()), move || again.look(look));
            }
            _ => cells.leave(look),
        });
    }

    /// Scrolls to a `cell` that is not built. The first try brings its row to the near end of the
    /// view, as a step of one row would. Later ones take a view of rows at a time.
    fn bring_in(&self, cell: usize, look: &Look) {
        let geometry = self.geometry.get_untracked();
        let top = geometry.top(cell);
        let spare = (look.view - geometry.cell_height).max(0.0);
        let below = matches!(look.key, Key::Down | Key::Right);
        let at_end = below == (look.scrolls == 0);
        let offset = if at_end { top - spare } else { top };
        // `None` when the app disposed of its offset signal. The search then ends at its bound.
        self.offset.try_set(offset.max(0.0));
    }

    /// Moves the focus out of the grid, and scrolls back if the search had scrolled. In a window
    /// with no other stop the focus goes round to the grid's far end.
    fn leave(self: &Rc<Self>, look: Look) {
        if look.scrolls > 0
            && let Some(offset) = look.offset
        {
            self.offset.try_set(offset);
        }
        let out = match look.key {
            Key::Down | Key::Right => FocusTo::After(look.body),
            _ => FocusTo::Before(look.body),
        };
        let cells = Rc::clone(self);
        // Nothing painted takes the focus, so it goes back to the cell it came from.
        move_focus_or_else(out, move || {
            let from = cells.slot_of(look.from).into_iter().collect();
            move_focus(FocusTo::FirstIn(from));
        });
    }
}

#[derive(Clone, Copy)]
struct Look {
    key: Key,
    body: ElementId,
    /// The part of the viewport that the bars leave free, in dp.
    view: f32,
    /// The cell that had the focus, and the scroll offset then.
    from: usize,
    offset: Option<f32>,
    next: Option<usize>,
    scrolls: usize,
}
