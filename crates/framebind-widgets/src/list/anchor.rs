//! Keeps the rows of a measured list still on screen when rows above them take new heights.
//!
//! The anchor is the row at the viewport's top. Before the height index changes, the list notes it
//! ([`Anchoring::note`]). If the change moves the anchor's top, one effect moves the view by the
//! same distance ([`Anchoring::correct`]), after all the heights of a layout round are written and
//! before the paint.
//!
//! The anchor is a row and how far the viewport's top is into it, in `f64`. An `f32` offset moves
//! in steps of 0.25 dp and more far down a list, so the anchor follows the change of the offset and
//! is not worked out from it again.
//!
//! A scroll up can go past the built rows in one step (a page, a fast fling). The row that was at
//! the top then stays the anchor while it still shows, and the new rows grow upwards from it. Once
//! they are laid out, the row at the top takes over ([`Anchoring::hand_over`]).
//!
//! With sticky rows the anchor is the first row that shows below the pinned header
//! ([`Anchoring::edge`]). A handle's row call names the row to keep ([`RowGoal`]).

use std::cell::{Cell, OnceCell, RefCell};

use framebind_core::{MAX_DP, Signal, signal};

use super::heights::HeightIndex;
use super::sticky::Headers;
use crate::scroll::{LastMove, ScrollHook};

/// How far an item is searched for around its old row when the items change, each way.
pub(super) const MAX_ITEM_SEARCH_ROWS: usize = 1_000;

/// The row that now holds the item that was in `row`. When the item is gone, the row of the nearest
/// item that was built below it. `was_row` gives the row that an item was built in, from the row it
/// is in now.
pub(super) fn find_item(
    row: usize,
    len: usize,
    was_row: impl Fn(usize) -> Option<usize>,
) -> Option<usize> {
    let mut nearest_below: Option<(usize, usize)> = None;
    for away in 0..=MAX_ITEM_SEARCH_ROWS {
        let below = Some(row + away);
        let above = row.checked_sub(away).filter(|_| away > 0);
        for now in [below, above].into_iter().flatten().filter(|&r| r < len) {
            match was_row(now) {
                Some(was) if was == row => return Some(now),
                Some(was) if was > row && nearest_below.is_none_or(|(w, _)| was < w) => {
                    nearest_below = Some((was, now));
                }
                _ => {}
            }
        }
    }
    nearest_below.map(|(_, now)| now)
}

/// How far an `f32` near `offset` can be from the position it stands for, in dp.
fn rounding(offset: f32) -> f64 {
    f64::from(offset.abs().max(1.0) * f32::EPSILON)
}

/// See the module docs.
#[derive(Clone, Copy)]
struct Anchor {
    row: usize,
    /// How far the viewport's top is into the row, in dp. Negative when the row starts below it:
    /// past the list's start, under a pinned header, or after a scroll up that keeps the row.
    into: f64,
    /// The scroll offset at which it was noted.
    offset: f32,
}

impl Anchor {
    const START: Anchor = Anchor {
        row: 0,
        into: 0.0,
        offset: 0.0,
    };

    /// The viewport's top in the content, in dp. The offset has to go there for the anchor to stay
    /// still.
    fn position(&self, index: &HeightIndex) -> f64 {
        index.top(self.row) + self.into
    }

    /// Takes the first row that shows with the viewport's top at `position`. A pinned header covers
    /// the first `edge` dp.
    fn place(&mut self, index: &HeightIndex, position: f64, edge: f64) {
        self.row = index.row_at(position + edge);
        self.into = position - index.top(self.row);
    }

    /// Follows a scroll to `offset`. A difference between the position and the old offset is a
    /// correction still to be made, and is kept unless it is only rounding.
    ///
    /// The row stays the anchor while it starts less than `keep_within` dp below the viewport's
    /// top. Otherwise the row at the top takes over.
    fn scroll_to(
        &mut self,
        index: &HeightIndex,
        offset: f32,
        keep_within: f64,
        edge: impl Fn(f64) -> f64,
    ) {
        if offset.to_bits() == self.offset.to_bits() {
            return;
        }
        let mut owed = self.position(index) - f64::from(self.offset);
        if owed.abs() <= rounding(self.offset) {
            let most = rounding(offset);
            owed = owed.clamp(-most, most);
        }
        self.offset = offset;
        let position = f64::from(offset) + owed;
        self.into = position - index.top(self.row);
        let edge = edge(position);
        if self.into >= -edge || -self.into >= keep_within {
            self.place(index, position, edge);
        }
    }
}

/// The row that a handle's row call brings to the viewport's top.
#[derive(Clone, Copy)]
struct RowGoal {
    row: usize,
    /// The offset the view was last sent to for it: the row's top, less the header pinned over it.
    top: f32,
}

/// The anchor of one measured list and the view it is kept in.
pub(super) struct Anchoring {
    hook: ScrollHook,
    anchor: Cell<Anchor>,
    goal: Cell<Option<RowGoal>>,
    /// Changes when the view has to be corrected. The effect that does it reads it.
    owed: Signal<u64>,
    /// Counts the row calls. The rows' keys read it, so they run after a call.
    row_calls: Signal<u64>,
    calls_seen: Cell<u64>,
    /// How many built rows have not been laid out yet.
    waiting: Cell<usize>,
    /// The range of built rows.
    built: Cell<(usize, usize)>,
    headers: OnceCell<Headers>,
}

impl Anchoring {
    pub(super) fn new() -> Self {
        Anchoring {
            hook: ScrollHook::default(),
            anchor: Cell::new(Anchor::START),
            goal: Cell::new(None),
            owed: signal(0),
            row_calls: signal(0),
            calls_seen: Cell::new(0),
            waiting: Cell::new(0),
            built: Cell::new((0, 0)),
            headers: OnceCell::new(),
        }
    }

    pub(super) fn set_headers(&self, headers: Headers) {
        // Set once, when the list is built.
        let _ = self.headers.set(headers);
    }

    /// Call this before the index is borrowed (see [`Headers::refresh`]).
    pub(super) fn refresh_headers(&self) {
        if let Some(headers) = self.headers.get() {
            headers.refresh();
        }
    }

    /// The height of the header that will be pinned over `row`, in dp.
    fn covered(&self, index: &HeightIndex, row: usize) -> f64 {
        let header = self.headers.get().and_then(|headers| headers.over(row));
        header.map_or(0.0, |header| f64::from(index.height(header)))
    }

    /// The offset that a call of `row` goes to.
    pub(super) fn called_top(&self, index: &HeightIndex, row: usize) -> f32 {
        (index.top(row) - self.covered(index, row)) as f32
    }

    /// How much a pinned header covers with the viewport's top at `position`, in dp. The next
    /// header may have pushed part of it out.
    fn edge(&self, index: &HeightIndex, position: f64) -> f64 {
        let around = self.headers.get().filter(|_| position > 0.0);
        let Some((header, next)) = around.and_then(|h| h.around(index.row_at(position))) else {
            return 0.0;
        };
        if index.top(header) >= position {
            return 0.0;
        }
        let height = f64::from(index.height(header));
        next.map_or(height, |next| height.min(index.top(next) - position))
    }

    fn pins_anchor(&self, index: &HeightIndex, row: usize) -> bool {
        let anchor = self.anchor.get();
        let header = self
            .headers
            .get()
            .and_then(|headers| headers.over(anchor.row));
        header == Some(row) && index.top(row) < f64::from(anchor.offset)
    }

    pub(super) fn is_built(&self, row: usize) -> bool {
        let (first, end) = self.built.get();
        (first..end).contains(&row)
    }

    pub(super) fn hook(&self) -> ScrollHook {
        self.hook.clone()
    }

    /// Counts a built row that waits for its first height.
    pub(super) fn row_built(&self) {
        self.waiting.set(self.waiting.get() + 1);
    }

    /// The row got its first height, or went before that.
    pub(super) fn row_arrived(&self) {
        self.waiting.set(self.waiting.get() - 1);
    }

    pub(super) fn set_built(&self, range: (usize, usize)) {
        self.built.set(range);
    }

    /// Makes the row at the viewport's top the anchor again after a scroll up that kept another.
    /// That row must be built, which the count of waiting rows does not tell between a correction
    /// and the next build.
    fn hand_over(&self, index: &HeightIndex) {
        let mut anchor = self.anchor.get();
        if anchor.into >= 0.0 || anchor.row == 0 || self.waiting.get() > 0 {
            return;
        }
        let position = anchor.position(index);
        let edge = self.edge(index, position);
        if anchor.into < -edge && self.is_built(index.row_at(position + edge)) {
            anchor.place(index, position, edge);
            self.anchor.set(anchor);
        }
    }

    /// Notes the anchor where the view is now. Call it before every change of `index`, before a
    /// correction, and before the rows to build are worked out.
    pub(super) fn note(&self, index: &HeightIndex) {
        let Some(offset) = self.hook.offset() else {
            return;
        };
        let last_move = self.hook.last_move();
        if last_move != LastMove::RowCall {
            self.goal.set(None);
        }
        self.hand_over(index);
        let mut anchor = self.anchor.get();
        match self.goal.get() {
            Some(goal) if goal.top.to_bits() == offset.to_bits() => {
                anchor = Anchor {
                    row: goal.row,
                    into: -self.covered(index, goal.row),
                    offset,
                };
            }
            _ => {
                let keeps = offset > 0.0 || last_move == LastMove::Page;
                let keep_within = if keeps { self.hook.viewport() } else { 0.0 };
                anchor.scroll_to(index, offset, f64::from(keep_within), |position| {
                    self.edge(index, position)
                });
            }
        }
        self.anchor.set(anchor);
    }

    /// The anchor row if it starts below the viewport's top.
    pub(super) fn row_below_top(&self) -> Option<usize> {
        let anchor = self.anchor.get();
        (anchor.into < 0.0).then_some(anchor.row)
    }

    /// Row `row` became `change` dp taller. `first` is its first height since it was built. Returns
    /// whether the view needs a correction ([`Anchoring::owe`]).
    ///
    /// The row of a row call stays at the top while the rows around it are laid out. A later change
    /// of height comes from the app, and the usual anchor applies.
    ///
    /// A pinned header's height moves the tops of the rows and the edge below it alike, so the view
    /// stays.
    pub(super) fn row_changed(
        &self,
        index: &HeightIndex,
        row: usize,
        change: f64,
        first: bool,
    ) -> bool {
        if !first && !self.hook.moves_by_itself() {
            self.goal.set(None);
        }
        if self.pins_anchor(index, row) {
            let anchor = self.anchor.get();
            let into = anchor.into - change;
            self.anchor.set(Anchor { into, ..anchor });
            return self.goal.get().is_some();
        }
        (row < self.anchor.get().row && change != 0.0) || self.goal.get().is_some()
    }

    /// Row `row` was laid out. If it is the anchor and now ends above the viewport's top, the row
    /// at the top takes over.
    pub(super) fn row_laid_out(&self, index: &HeightIndex, row: usize) {
        let mut anchor = self.anchor.get();
        let position = anchor.position(index);
        let edge = self.edge(index, position);
        if row == anchor.row && anchor.into + edge >= f64::from(index.height(row)) {
            anchor.place(index, position, edge);
            self.anchor.set(anchor);
        }
    }

    /// The number of rows changed. `position` is the [`Anchoring::position`] before that.
    pub(super) fn count_changed(&self, index: &HeightIndex, position: f64) {
        let mut anchor = self.anchor.get();
        if anchor.row >= index.len() {
            anchor.place(index, position, self.edge(index, position));
            self.anchor.set(anchor);
        }
        let called = self.row_calls.get_untracked() != self.calls_seen.get();
        let kept = called || self.hook.moves_by_itself();
        self.goal
            .set(self.goal.get().filter(|g| kept && g.row < index.len()));
    }

    /// The viewport's top, in dp.
    pub(super) fn position(&self, index: &HeightIndex) -> f64 {
        self.anchor.get().position(index)
    }

    /// Asks for a correction in the next round of this flush. Do not hold a borrow of the index.
    pub(super) fn owe(&self) {
        self.owed.update(|n| *n = n.wrapping_add(1));
    }

    /// Subscribes the running effect to [`Anchoring::owe`].
    pub(super) fn track_owed(&self) {
        self.owed.get();
    }

    /// A row call: the view goes to `top` dp next.
    pub(super) fn call_row(&self, row: usize, top: f32) {
        self.goal.set(Some(RowGoal { row, top }));
        self.row_calls.update(|n| *n = n.wrapping_add(1));
    }

    /// Whether a row call came since the last time this was asked. Tracked.
    pub(super) fn take_row_call(&self) -> bool {
        let calls = self.row_calls.get();
        self.calls_seen.replace(calls) != calls
    }

    /// The anchor row if its item is to be kept. At the start of the list a new first row should
    /// show instead.
    pub(super) fn kept_row(&self) -> Option<usize> {
        let anchor = self.anchor.get();
        (anchor.offset > 0.0).then_some(anchor.row)
    }

    /// The anchor's item is in `row` now. The row of a running row call moves along.
    pub(super) fn move_to_row(&self, row: usize) {
        let mut anchor = self.anchor.get();
        let goal = self.goal.get().filter(|_| self.hook.moves_by_itself());
        self.goal.set(goal.map(|g| RowGoal {
            row: (g.row + row).saturating_sub(anchor.row),
            ..g
        }));
        anchor.row = row;
        self.anchor.set(anchor);
    }

    /// Moves the view so that the anchor stays where it was on screen. `room` is the content inset,
    /// which lengthens the scroll range. No borrow of the index is held while the view moves.
    pub(super) fn correct(&self, index: &RefCell<HeightIndex>, room: f32) {
        let (by, content, goal) = {
            let index = index.borrow();
            self.note(&index);
            let goal = self.goal.get().map(|g| RowGoal {
                top: self.called_top(&index, g.row),
                ..g
            });
            let anchor = self.anchor.get();
            let by = anchor.position(&index) as f32 - anchor.offset;
            (by, (index.total() as f32 + room).min(MAX_DP), goal)
        };
        if by == 0.0 && goal.is_none() {
            return;
        }
        self.hook.correct(by, content, goal.map(|g| g.top));
        self.goal.set(goal);
        self.settle(&index.borrow());
    }

    /// Takes the view's offset after a correction. If the range ended before the anchor's place,
    /// the row at the top becomes the anchor.
    fn settle(&self, index: &HeightIndex) {
        let Some(offset) = self.hook.offset() else {
            return;
        };
        let mut anchor = self.anchor.get();
        anchor.offset = offset;
        if (anchor.position(index) - f64::from(offset)).abs() > rounding(offset) {
            let position = f64::from(offset);
            anchor.place(index, position, self.edge(index, position));
        }
        self.anchor.set(anchor);
    }
}
