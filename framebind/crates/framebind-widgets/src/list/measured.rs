//! Rows as tall as their content, placed by a height index.
//!
//! A slot has no height of its own. An effect writes its laid-out height to the index
//! ([`Measured::measure`]), and everything that reads the index follows a revision signal in the
//! same flush.
//!
//! A row built in one layout round is measured in the next, and a frame has 3 rounds
//! ([`App::frame`](framebind_core::App::frame)). Two guesses save rounds. Before the first layout
//! the viewport counts as tall as the window. And unmeasured rows count at the mean of the measured
//! rows above them when that is less than the estimate ([`MeanHeight`]), so short rows are built
//! all at once. If the third round is not enough, the next frame goes on from there.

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

/// Smaller differences are rounding of the layout and are not written, in dp.
const MIN_HEIGHT_CHANGE_DP: f32 = 0.01;

/// How many measured rows it takes before their mean counts. A single short row, such as a
/// collapsed banner, must not make the list build a screen of rows at its height.
const MIN_MEAN_ROWS: u32 = 4;

pub(super) fn max_rows(estimate: f32) -> usize {
    ((MAX_DP / estimate).floor() as usize).min(MAX_MEASURED_ROWS)
}

/// The rows of one measured list.
pub(crate) struct Measured {
    index: RefCell<HeightIndex>,
    /// Changes after every change of the index.
    revision: Signal<u64>,
    anchoring: Anchoring,
    /// The room for bars at the ends of the content.
    inset: Inset,
}

impl Measured {
    pub(super) fn new(estimate: f32, inset: Inset) -> Self {
        Measured {
            index: RefCell::new(HeightIndex::new(estimate)),
            revision: signal(0),
            anchoring: Anchoring::new(),
            inset,
        }
    }

    pub(super) fn set_headers(&self, headers: Headers) {
        self.anchoring.set_headers(headers);
    }

    /// Takes the height of a header's pinned copy, unless the header's own row is built and gives
    /// it.
    pub(super) fn measure_header(&self, row: usize, height: f32) {
        if !self.anchoring.is_built(row) {
            self.measure(row, height, true);
        }
    }

    fn correct(&self) {
        let room = untrack(|| self.inset.get());
        self.anchoring.refresh_headers();
        self.anchoring
            .correct(&self.index, room.start() + room.end());
    }

    /// The view binds it, and the list moves the view through it.
    pub(super) fn scroll_hook(&self) -> ScrollHook {
        self.anchoring.hook()
    }

    fn changed(&self) {
        self.revision.update(|r| *r = r.wrapping_add(1));
    }

    /// `rows` is already cut to [`max_rows`].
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

    /// Writes the laid-out height of `row` to the index. All heights go through here, so the anchor
    /// is noted before each. `first` is its first layout since it was built.
    ///
    /// A height below [`MIN_ROW_HEIGHT`] is stored as that, so a run of empty rows does not build
    /// the whole list.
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

    /// After the items changed, finds the row of the anchor's item with `find`, given its old row
    /// and the number of rows, and moves the view with it. Does nothing after a row call in the
    /// same flush, which names its row in the new items. Tracks row calls.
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

    /// In dp. Tracked.
    pub(super) fn top_dp(&self, row: usize) -> f32 {
        self.revision.get();
        self.index.borrow().top(row) as f32
    }

    /// At `offset` dp. Tracked.
    pub(super) fn row_at(&self, offset: f32) -> usize {
        self.revision.get();
        self.index.borrow().row_at(f64::from(offset))
    }

    /// In dp. Tracked.
    fn total_dp(&self) -> f32 {
        self.revision.get();
        self.index.borrow().total() as f32
    }

    /// The rows to build (tracked). After a scroll up that keeps a row, also the rows that will
    /// show above it.
    ///
    /// It notes the anchor, because the runtime runs this before the closure of the keys. That
    /// writes no signal and gives the same result when done twice.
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

    pub(super) fn set_built(&self, range: (usize, usize)) {
        self.anchoring.set_built(range);
    }

    /// Where a row call goes. The index is clamped to the last row.
    pub(super) fn row_calls(self: &Rc<Self>, rows: Rc<dyn Fn() -> usize>) -> RowCall {
        let m = Rc::clone(self);
        Box::new(move |row| {
            // Counts rows that were added in the same handler, as the effect below runs later.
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

    /// Lays out the content box and lets the view follow the anchor. Returns the range of rows to
    /// build at the offset `shown`.
    pub(super) fn bind_body(
        self: &Rc<Self>,
        cx: &mut BuildCx,
        body: ElementId,
        rows: Rc<dyn Fn() -> usize>,
        viewport: ElementId,
        shown: Signal<f32>,
    ) -> Memo<(usize, usize)> {
        // Runs now, before anything reads the index.
        let m = Rc::clone(self);
        effect(move || m.set_len(rows()));
        // Made before the rows' own effects, so one run answers all the heights of the last round.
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
            // From the rows' top, so the rows under a top bar are built too.
            m.range(shown.get() - m.inset.get().start(), height)
        })
    }

    /// `at` is the signal of the row's index.
    pub(super) fn bind_slot(self: &Rc<Self>, cx: &mut BuildCx, slot: ElementId, at: Signal<usize>) {
        let m = Rc::clone(self);
        cx.bind_layout(slot, move || {
            slot_layout(m.top_dp(at.get()), Dimension::Auto)
        });
    }

    /// Writes the slot's height whenever its frame or its index changes.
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
            // The frame is all 0 before the first layout.
            if laid_out != LayoutFrame::default() {
                built.list.measure(row, laid_out.h, built.waits);
                built.arrive();
            }
        });
    }
}

/// A built row that may wait for its first height. If it goes before that, the drop counts it out.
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

/// The row at `offset`, counting up from `row`, whose top lies below it.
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

/// What a walk over the rows counts each at: the measured height, or else the smaller of the
/// estimate and the mean of the measured rows so far, once there are [`MIN_MEAN_ROWS`].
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

    /// Call it for each row of the walk in turn.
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

/// The rows to build, `first..end`: the visible ones and [`BUFFER`] more on each side. Empty when
/// `offset` lies past the end, which happens for one layout after the list shrank.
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
