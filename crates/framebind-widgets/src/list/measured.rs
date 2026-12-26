//! Measured rows: a list whose rows are as tall as their content, placed by a height index.
//!
//! Each built row's slot sits at the index's top of its row, with no height of its own: the row
//! inside sets it. The slot's [frame signal](BuildCx::frame_signal) reports the laid-out height,
//! and an effect writes it to the index ([`Measured::measure`], the one way in). Every reader of
//! the index (the built range, the content's height, each slot's top) reads the revision signal
//! that the write bumps, so all of them follow in the same flush. When a row above the viewport
//! changed, the view moves with it, so the rows on screen stay where they are (see `anchor`).
//!
//! A row built in one layout round is measured in the next, and a frame has 3 rounds
//! ([`App::frame`](framebind_core::App::frame)). Two guesses save rounds:
//!
//! - Before the viewport's first layout, the range is for a viewport as tall as the window, so
//!   the first round measures the rows that show.
//! - The range counts a row not measured at the mean height of the measured rows above it in
//!   the viewport, when there are at least [`MIN_MEAN_ROWS`] and that is under the estimate, so
//!   rows much shorter than the estimate are built at once and not a few in each round.
//!
//! A frame whose layout still moves after the third round is painted as it is, and core asks for
//! the next one, which measures the rows built last and goes on from there. Core allows 8 such
//! frames in a row ([`FrameOutput::effects_capped`](framebind_core::FrameOutput::effects_capped)).

use std::cell::RefCell;
use std::rc::Rc;

use framebind_core::{
    BuildCx, Dimension, ElementId, LayoutFrame, LayoutStyle, MAX_DP, Memo, Signal, effect, memo,
    signal, untrack,
};

use super::anchor::Anchoring;
use super::heights::{HeightIndex, MAX_MEASURED_ROWS};
use super::sticky::Headers;
use super::{BUFFER, MIN_ROW_HEIGHT, slot_layout};
use crate::scroll::{Inset, RowCall, ScrollHook, finite};

/// A measured row's new height is written to the index only when it differs from the stored one
/// by more than this, in dp: layout's rounding never rewrites a row.
const MIN_HEIGHT_CHANGE_DP: f32 = 0.01;

/// How many measured rows the range walks before it counts the rows not measured at their mean.
/// Under this it counts the estimate, so one short row (a collapsed banner above data that comes
/// later) never makes it build a screen of rows at that height. This many very short rows in a
/// row, above rows not measured, still do: one round then builds up to a row per dp of the
/// viewport, and the next drops those that do not show.
const MIN_MEAN_ROWS: u32 = 4;

/// The most rows a measured list holds with rows estimated `estimate` dp tall: the rows whose
/// estimated bottom fits in [`MAX_DP`], as a fixed list's, and at most [`MAX_MEASURED_ROWS`].
pub(super) fn max_rows(estimate: f32) -> usize {
    ((MAX_DP / estimate).floor() as usize).min(MAX_MEASURED_ROWS)
}

/// The height index of one measured list, the signal that tells its readers it changed, and what
/// keeps the rows on screen still when it does.
pub(crate) struct Measured {
    index: RefCell<HeightIndex>,
    /// Bumped (in place) after every change of the index.
    revision: Signal<u64>,
    anchoring: Anchoring,
    /// The room for bars at the ends of the content.
    inset: Inset,
}

impl Measured {
    /// An empty index whose rows not measured are `estimate` dp tall, in a view under `inset`.
    /// Makes its signals in the current scope.
    pub(super) fn new(estimate: f32, inset: Inset) -> Self {
        Measured {
            index: RefCell::new(HeightIndex::new(estimate)),
            revision: signal(0),
            anchoring: Anchoring::new(),
            inset,
        }
    }

    /// Tells the list its sticky headers.
    pub(super) fn set_headers(&self, headers: Headers) {
        self.anchoring.set_headers(headers);
    }

    /// The copy of header `row` was laid out `height` dp tall. The index takes it when the row
    /// itself is not built, which else tells its own height.
    pub(super) fn measure_header(&self, row: usize, height: f32) {
        if !self.anchoring.is_built(row) {
            self.measure(row, height, true);
        }
    }

    /// Moves the view to its anchor ([`Anchoring::correct`]).
    fn correct(&self) {
        let room = untrack(|| self.inset.get());
        self.anchoring.refresh_headers();
        self.anchoring
            .correct(&self.index, room.start() + room.end());
    }

    /// The hook through which the list keeps its view still: the view binds it.
    pub(super) fn scroll_hook(&self) -> ScrollHook {
        self.anchoring.hook()
    }

    fn changed(&self) {
        self.revision.update(|r| *r = r.wrapping_add(1));
    }

    /// Makes the index hold `rows` rows (already cut to [`max_rows`]).
    fn set_len(&self, rows: usize) {
        self.anchoring.refresh_headers();
        let mut index = self.index.borrow_mut();
        if index.len() == rows {
            return;
        }
        self.anchoring.note(&index);
        let position = self.anchoring.position(&index);
        index.set_len(rows);
        self.anchoring.count_changed(&index, position);
        drop(index);
        self.changed();
    }

    /// Writes row `row`'s laid-out `height` to the index: a row never measured always (one at the
    /// estimate is measured too, and [`measured_range`] counts it so), any other when it differs
    /// from the stored height by more than [`MIN_HEIGHT_CHANGE_DP`]. `first` says that the row has
    /// not been laid out since it was built: the index can hold an old height of it. Every write
    /// of a height goes through here, so the anchor is noted before each. A height under
    /// [`MIN_ROW_HEIGHT`] is stored as that, as a fixed list's rows are, so a run of empty rows
    /// never builds the whole list.
    fn measure(&self, row: usize, height: f32, first: bool) {
        let height = height.max(MIN_ROW_HEIGHT);
        self.anchoring.refresh_headers();
        let mut index = self.index.borrow_mut();
        if row >= index.len() {
            return;
        }
        self.anchoring.note(&index);
        let same = (index.height(row) - height).abs() <= MIN_HEIGHT_CHANGE_DP;
        if index.is_measured(row) && same {
            self.anchoring.row_laid_out(&index, row);
            return;
        }
        let change = index.set(row, height);
        let owed = self.anchoring.row_changed(&index, row, change, first);
        self.anchoring.row_laid_out(&index, row);
        drop(index);
        self.changed();
        if owed {
            self.anchoring.owe();
        }
    }

    /// The items may have moved: finds the row the anchor's item is in now with `find`
    /// ([`find_item`](super::anchor::find_item)), given the row it was in and the count of rows,
    /// and moves the view with it at once, so the range that is read next is the one around it.
    /// Not after a row call in the same flush, which names its row in the new items. Tracked: a
    /// row call runs the running effect again.
    pub(super) fn follow_item(&self, find: impl FnOnce(usize, usize) -> Option<usize>) {
        let called = self.anchoring.take_row_call();
        self.anchoring.refresh_headers();
        let len = {
            let index = self.index.borrow();
            self.anchoring.note(&index);
            index.len()
        };
        let Some(row) = self.anchoring.kept_row().filter(|_| !called) else {
            return;
        };
        if let Some(now) = find(row, len).filter(|&now| now != row) {
            self.anchoring.move_to_row(now);
            self.correct();
        }
    }

    /// Row `row`'s top in dp, tracked: it follows every change of the index.
    pub(super) fn top_dp(&self, row: usize) -> f32 {
        self.revision.get();
        self.index.borrow().top(row) as f32
    }

    /// The row at `offset` dp, tracked.
    pub(super) fn row_at(&self, offset: f32) -> usize {
        self.revision.get();
        self.index.borrow().row_at(f64::from(offset))
    }

    /// The content's height in dp, tracked: the index's total (layout holds it to [`MAX_DP`]).
    fn total_dp(&self) -> f32 {
        self.revision.get();
        self.index.borrow().total() as f32
    }

    /// The rows to build, tracked: see [`measured_range`]. After a scroll up that keeps a row
    /// below the viewport's top, also the rows that show above it once they are laid out
    /// ([`top_row_above`]).
    ///
    /// The anchor is noted first. The runtime brings the range up to date before the keys' own
    /// closure runs, so the note there comes too late for it. It writes no signal, and noting
    /// twice is noting once, so the range stays a function of what it reads.
    fn range(&self, offset: f32, viewport: f32) -> (usize, usize) {
        self.revision.get();
        self.anchoring.refresh_headers();
        let index = self.index.borrow();
        self.anchoring.note(&index);
        let (first, end) = measured_range(&index, offset, viewport);
        match self.anchoring.row_below_top() {
            Some(row) if first < end => {
                let top = top_row_above(&index, row, offset);
                (first.min(top.saturating_sub(BUFFER)), end)
            }
            _ => (first, end),
        }
    }

    /// The rows built are `range` from now on.
    pub(super) fn set_built(&self, range: (usize, usize)) {
        self.anchoring.set_built(range);
    }

    /// What a handle's row calls ask: the index's top of the row, clamped to the last of
    /// `rows()`; `None` with no rows. The list then keeps the view on that row.
    pub(super) fn row_calls(self: &Rc<Self>, rows: Rc<dyn Fn() -> usize>) -> RowCall {
        let m = Rc::clone(self);
        Box::new(move |row| {
            // Rows added in the same handler count: the effect on the count runs after it.
            m.set_len(rows());
            m.anchoring.refresh_headers();
            let index = m.index.borrow();
            let row = row.min(index.len().checked_sub(1)?);
            let top = m.anchoring.called_top(&index, row);
            drop(index);
            m.anchoring.call_row(row, top);
            Some(top)
        })
    }

    /// Binds the content box `body` to the index: the index follows `rows()`, the box is the
    /// index's total tall, and the view follows the anchor. Returns the range of rows to build,
    /// for the viewport's frame (the window's height before its first layout) at the offset
    /// `shown`.
    pub(super) fn bind_body(
        self: &Rc<Self>,
        cx: &mut BuildCx,
        body: ElementId,
        rows: Rc<dyn Fn() -> usize>,
        viewport: ElementId,
        shown: Signal<f32>,
    ) -> Memo<(usize, usize)> {
        // Runs now, before anything reads the index, and again whenever the count changes.
        let m = Rc::clone(self);
        effect(move || m.set_len(rows()));
        // Before the rows' own effects, so one run answers all the heights written in the round
        // before.
        let m = Rc::clone(self);
        effect(move || {
            m.anchoring.track_owed();
            m.correct();
        });
        let m = Rc::clone(self);
        cx.bind_layout(body, move || LayoutStyle {
            height: Dimension::Dp(m.total_dp()),
            shrink: 0.0,
            ..LayoutStyle::default()
        });
        let viewport_frame = cx.frame_signal(viewport);
        let m = Rc::clone(self);
        let window = cx.env().window_size;
        memo(move || {
            let laid_out = viewport_frame.get();
            let height = if laid_out == LayoutFrame::default() {
                window.get().height
            } else {
                laid_out.h
            };
            // From the rows' top: the rows under a top bar are built too.
            m.range(shown.get() - m.inset.get().start(), height)
        })
    }

    /// Places `slot`, the slot of the row whose index is `at`, at the index's top of its row,
    /// as tall as its content.
    pub(super) fn bind_slot(self: &Rc<Self>, cx: &mut BuildCx, slot: ElementId, at: Signal<usize>) {
        let m = Rc::clone(self);
        cx.bind_layout(slot, move || {
            slot_layout(m.top_dp(at.get()), Dimension::Auto)
        });
    }

    /// Writes the laid-out height of `slot` to the index for row `at`, each time the slot's
    /// frame changes and when the row moves to another index.
    pub(super) fn measure_slot(
        self: &Rc<Self>,
        cx: &mut BuildCx,
        slot: ElementId,
        at: Signal<usize>,
    ) {
        let frame = cx.frame_signal(slot);
        let mut built = BuiltRow::new(self);
        effect(move || {
            let laid_out = frame.get();
            let row = at.get();
            // All zeros until the row's first layout; a laid-out row is as wide as the list.
            if laid_out != LayoutFrame::default() {
                built.list.measure(row, laid_out.h, built.waits);
                built.arrive();
            }
        });
    }
}

/// A built row and whether it waits for its first height. The list counts the rows that wait
/// ([`Anchoring`]); one that goes before its layout is counted out when its effect is dropped.
struct BuiltRow {
    list: Rc<Measured>,
    waits: bool,
}

impl BuiltRow {
    fn new(list: &Rc<Measured>) -> Self {
        list.anchoring.row_built();
        BuiltRow {
            list: Rc::clone(list),
            waits: true,
        }
    }

    fn arrive(&mut self) {
        if std::mem::take(&mut self.waits) {
            self.list.anchoring.row_arrived();
        }
    }
}

impl Drop for BuiltRow {
    fn drop(&mut self) {
        self.arrive();
    }
}

/// The row at `offset` counted up from `row`, whose top lies below it: measured rows count their
/// height, and the others what [`MeanHeight`] says, as the walk down from the top counts them. So
/// rows much shorter than the estimate are built at once here too, and not a few in each round.
fn top_row_above(index: &HeightIndex, row: usize, offset: f32) -> usize {
    let start = f64::from(finite(offset));
    let mut mean = MeanHeight::new(index);
    let (mut top, mut y) = (row, index.top(row));
    while top > 0 && y > start {
        top -= 1;
        y -= mean.count(index, top);
    }
    top
}

/// What a walk over the rows counts each at: a measured row its height, another the estimate, or
/// the mean height of the measured rows walked so far when those are at least [`MIN_MEAN_ROWS`]
/// and it is less (see the module doc).
struct MeanHeight {
    estimate: f64,
    sum: f64,
    measured: u32,
}

impl MeanHeight {
    fn new(index: &HeightIndex) -> Self {
        MeanHeight {
            estimate: f64::from(index.estimate()),
            sum: 0.0,
            measured: 0,
        }
    }

    /// What `row`, the next of the walk, counts.
    fn count(&mut self, index: &HeightIndex, row: usize) -> f64 {
        if index.is_measured(row) {
            let height = f64::from(index.height(row));
            self.sum += height;
            self.measured += 1;
            height
        } else if self.measured >= MIN_MEAN_ROWS {
            (self.sum / f64::from(self.measured)).min(self.estimate)
        } else {
            self.estimate
        }
    }
}

/// The rows to build, `first..end`, for the viewport `viewport` dp tall at `offset`: the ones
/// it shows (any part of) and [`BUFFER`] more on each side, within the index's rows. Empty when
/// the offset lies at or past the end (the list shrank under it; the clamp comes with the next
/// layout).
///
/// The top row is the index's row at `offset`. Below it each row counts what [`MeanHeight`]
/// says. Every height is at least [`MIN_ROW_HEIGHT`], so the walk is about `viewport` rows long
/// at most.
pub(super) fn measured_range(index: &HeightIndex, offset: f32, viewport: f32) -> (usize, usize) {
    let len = index.len();
    let start = f64::from(finite(offset));
    let edge = start + f64::from(finite(viewport).max(0.0));
    if len == 0 || start >= index.total() {
        return (len, len);
    }
    let top = index.row_at(start);
    let mut mean = MeanHeight::new(index);
    let (mut row, mut y) = (top, index.top(top));
    while row < len && y < edge {
        y += mean.count(index, row);
        row += 1;
    }
    let end = row.saturating_add(BUFFER).min(len);
    let first = top.saturating_sub(BUFFER).min(end);
    (first, end)
}
