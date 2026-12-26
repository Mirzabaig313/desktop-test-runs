//! Where the cells of a lazy grid sit, which of them are built, and what a change of its width
//! keeps in view.
//!
//! The columns, a cell's size and the gap are one memo of the content box's width
//! ([`Geometry`]), so everything that places a cell reads one value, and a layout that leaves the
//! width as it was runs nothing.
//!
//! # A new width
//!
//! A desktop window that is resized gives an adaptive grid other columns, and a square grid
//! other heights, so the same offset shows other cells. The grid keeps the cell at the
//! viewport's top there:
//!
//! - It notes that cell, and how far the top is into its row, whenever the scroll moves
//!   ([`Cells::note`], in the memo of the built range, which runs then anyway).
//! - When the geometry changes, the built range is worked out for where that cell goes, not for
//!   the old offset, so the cells around it stay built, with their state.
//! - One effect then moves the view there ([`Cells::keep_top_cell`]), one round of the flush
//!   after the sizes that came with the new width: those still hold the old content's length,
//!   and would clamp the new offset to it.
//!
//! The cell stays noted until something scrolls, so a window dragged through many widths ends on
//! the cell it began with, and back at the first width the grid is where it was. At the start of
//! the grid (an offset of 0 or less) nothing is moved.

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

/// How many times an arrow key scrolls on past cells with nothing to focus before it leaves the
/// grid. Each time builds about a view of rows, all in the one flush of the key, so a grid of
/// thousands of blank cells does not hold up the frame.
const MAX_LOOK_SCROLLS: usize = 8;

/// How tall a cell is.
#[derive(Clone, Copy)]
pub(super) enum CellHeight {
    /// This many dp.
    Dp(f32),
    /// As tall as it is wide.
    Square,
}

/// What the app asked of the grid's cells.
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

/// The columns and the cells' size at one width, in dp.
#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    /// At least 1.
    columns: usize,
    cell_width: f32,
    cell_height: f32,
    gap: f32,
}

impl Geometry {
    /// From one row's top to the next one's.
    fn stride(self) -> f32 {
        self.cell_height + self.gap
    }

    /// The top of the row that holds `cell`.
    fn top(self, cell: usize) -> f32 {
        (cell / self.columns) as f32 * self.stride()
    }

    /// The length of the content that holds `cells`.
    fn length(self, cells: usize) -> f32 {
        let rows = cells.div_ceil(self.columns);
        (rows as f32 * self.stride() - self.gap).max(0.0)
    }

    /// [`Geometry::length`] with the `room` for bars at its ends, as the view's content is laid
    /// out: at most [`MAX_DP`].
    fn length_with(self, cells: usize, room: ContentInset) -> f32 {
        (self.length(cells) + room.start() + room.end()).min(MAX_DP)
    }

    /// The most cells whose rows fit in [`MAX_DP`].
    fn max_cells(self) -> usize {
        let rows = ((MAX_DP + self.gap) / self.stride()).floor() as usize;
        rows.saturating_mul(self.columns)
    }

    /// The box of `cell` in the content.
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

/// The cell at the viewport's top.
#[derive(Clone, Copy)]
struct TopCell {
    /// The first cell of the row there.
    cell: usize,
    /// How far the viewport's top is into that row and the gap below it, 0 to 1.
    into: f64,
    /// The scroll offset it was noted at.
    offset: f32,
}

/// A built cell's slot, by the signal of its index.
type BuiltCell = (Signal<usize>, ElementId);

/// The cells of one lazy grid: see the module doc.
pub(crate) struct Cells {
    len: Rc<dyn Fn() -> usize>,
    /// The content box's frame, which gives the width.
    body: Signal<LayoutFrame>,
    geometry: Memo<Geometry>,
    hook: ScrollHook,
    /// The geometry the scroll offset counts in; another one is an offset still to move.
    placed: Cell<Option<Geometry>>,
    top_cell: Cell<Option<TopCell>>,
    /// The cell the last row call named; it counts while nothing else scrolled since.
    called: Cell<Option<usize>>,
    warned: Cell<bool>,
    /// The view's offset, which an arrow key writes to bring in a cell that is not built.
    offset: Signal<f32>,
    built: RefCell<Vec<BuiltCell>>,
}

impl Cells {
    /// The cells `0..len()` in the content box `body`. Before its first layout, and while it has
    /// no width, they are laid out for the window's width.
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

    /// The hook through which a new width moves the view: the view binds it.
    pub(super) fn hook(&self) -> ScrollHook {
        self.hook.clone()
    }

    /// Whether the geometry is the laid-out box's, not the window's.
    fn laid_out(&self) -> bool {
        self.body.get_untracked().w > 0.0
    }

    /// How many cells the grid holds, tracked: `len()`, less those whose rows lie past
    /// [`MAX_DP`]. The first cut is told to the host's log, with the count of cells cut. A wider
    /// window can bring them back, so nothing asserts.
    pub(super) fn count(&self) -> usize {
        let len = (self.len)();
        let held = len.min(self.geometry.get().max_cells());
        if held < len && self.laid_out() && !self.warned.replace(true) {
            warn("GridCellsCut", (len - held) as u64);
        }
        held
    }

    /// Binds the content box `body`, whose frame these cells follow, as tall as their rows, and
    /// keeps the cell at the top of `viewport` there when the width changes. Returns the range of
    /// cells to build at the offset `shown`.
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
                // The round after a change.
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

    /// The cells to build, tracked: every cell of the rows [`visible_range`] gives.
    ///
    /// It notes the cell at the top first. That writes no signal, and noting twice is noting
    /// once, so the range stays a function of what it reads.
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

    /// Notes the cell at the top for the scroll `offset`, unless it was noted there already: it
    /// then stays the one kept, whatever the width did since.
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

    /// The cell a row call named, while the view is still where that call sent it.
    fn called_cell(&self) -> Option<usize> {
        let called = self.called.get()?;
        (self.hook.last_move() == LastMove::RowCall).then_some(called)
    }

    /// The offset that shows in `geometry` what the offset `now` showed before: the cell a row
    /// call brought to the top, or the one noted. `now` at the start, and with no cell noted.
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

    /// Moves the view so that the cell at its top is there in `geometry` too. A drag, a fling and
    /// an animated scroll go on from there, one to a cell to where that cell lies now.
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

    /// What a handle's row calls ask: the top of the row that holds a cell, the index clamped to
    /// the last cell; `None` with no cells.
    pub(super) fn row_calls(self: &Rc<Self>) -> RowCall {
        let cells = Rc::clone(self);
        Box::new(move |index| {
            let cell = index.min(cells.count().checked_sub(1)?);
            cells.called.set(Some(cell));
            Some(cells.geometry.get().top(cell))
        })
    }

    /// Places `slot`, the slot of the cell whose index is `at`, at its column and row.
    pub(crate) fn bind_slot(self: &Rc<Self>, cx: &mut BuildCx, slot: ElementId, at: Signal<usize>) {
        let cells = Rc::clone(self);
        cx.bind_layout(slot, move || cells.geometry.get().slot(at.get()));
        self.built.borrow_mut().push((at, slot));
        let cells = Rc::clone(self);
        on_cleanup(move || cells.built.borrow_mut().retain(|&(_, built)| built != slot));
    }

    /// The slot of the cell at `index`, if it is built.
    fn slot_of(&self, index: usize) -> Option<ElementId> {
        let built = self.built.borrow();
        let found = built.iter().find(|(at, _)| at.get_untracked() == index);
        found.map(|&(_, slot)| slot)
    }

    /// An arrow `key` with the focus in the cell of `slot`, in the content box `body`; the bars
    /// leave `view` dp of the viewport free. Whether the grid takes it: Right at the last cell and
    /// Left at the first are the focus order's own, in the cell and out of the grid.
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
        // Any built cell that way is found at once, the focused one's other controls first.
        let cells = Rc::clone(self);
        move_focus_or_else(within, move || cells.look(look));
        true
    }

    /// The cell an arrow goes to from `cell`. Down goes to the last cell from the row above it when
    /// the column has none there. `None` out of the grid.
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

    /// Asks for the focus on the first control in the built cells from `look.next` on. With none
    /// there it brings in the cells after them and looks again, and past the last cell, or after
    /// [`MAX_LOOK_SCROLLS`], the key leaves the grid.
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
                // Nothing is in no cells: this looks again once the cells are built.
                let again = Rc::clone(&cells);
                move_focus_or_else(FocusTo::FirstIn(Vec::new()), move || again.look(look));
            }
            _ => cells.leave(look),
        });
    }

    /// Scrolls to `cell`, which is not built. The first time its row comes to the near end of the
    /// view, as a step of one row looks; a longer search takes a view of rows at a time.
    fn bring_in(&self, cell: usize, look: &Look) {
        let geometry = self.geometry.get_untracked();
        let top = geometry.top(cell);
        let spare = (look.view - geometry.cell_height).max(0.0);
        let below = matches!(look.key, Key::Down | Key::Right);
        // Near the end the cell comes in at, and past it on a search.
        let at_end = below == (look.scrolls == 0);
        let offset = if at_end { top - spare } else { top };
        // `None` when the app disposed of its offset signal: the search ends at its bound.
        self.offset.try_set(offset.max(0.0));
    }

    /// The key leaves the grid, which goes back to where it was if a search scrolled it: to the
    /// stop after it or before it, or, in a window with no other, round to the grid's far end.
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
        // Nothing painted takes the focus: it stays with the cell it came from.
        move_focus_or_else(out, move || {
            let from = cells.slot_of(look.from).into_iter().collect();
            move_focus(FocusTo::FirstIn(from));
        });
    }
}

/// An arrow key's search for the next cell that takes the focus.
#[derive(Clone, Copy)]
struct Look {
    key: Key,
    body: ElementId,
    /// How much of the viewport the bars leave free, in dp.
    view: f32,
    /// The cell the focus was in, and the scroll offset then.
    from: usize,
    offset: Option<f32>,
    /// The next cell to look at.
    next: Option<usize>,
    /// How often it scrolled to cells that were not built.
    scrolls: usize,
}
