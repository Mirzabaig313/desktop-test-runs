//! What a measured list keeps still: the anchor, the row at the viewport's top, and how the view
//! follows it when rows above it take new heights.
//!
//! Before the height index changes, the list notes its anchor ([`Anchoring::note`]). When the
//! change moves the anchor's top, one effect of the list moves the view by the difference
//! ([`Anchoring::correct`]), so the row keeps its place on screen. It runs once for all the
//! heights written in one round of a flush, after the sizes of the layout they came from and
//! before the sizes they cause, and before the paint. It is never asked for after a paint, so it
//! keeps no app awake.
//!
//! The anchor is kept in `f64` as a row and how far the viewport's top is into it. The scroll's
//! offset is an `f32`, which far down a list moves in steps of 0.25 dp and more, so worked out
//! again from the offset the anchor could be the row above. It moves with the scroll by the
//! offset's change instead. Those sums are exact: every height is an `f32` of 1 dp or more and a
//! list is at most `MAX_DP` (2^23 dp) tall, which fits the 53 bits of an `f64`.
//!
//! # A scroll back into rows not built
//!
//! A scroll up can go past the rows built above the viewport in one step (a page, a fast fling).
//! The row at the new top is then not laid out, and what it takes over the estimate would push
//! down the rows that showed before. So the row that was at the top stays the anchor while it
//! still shows, below the viewport's top, and the new rows grow upwards from it. The row at the
//! new top takes over once it is built and no built row waits for its first height
//! ([`Anchoring::hand_over`]); nothing moves then, as both give the same position. A step that
//! leaves no row of before in view, and a scroll to the list's start other than a page, take the
//! row at the new top at once.
//!
//! One limit: a row built past the buffer whose height changes again in a later round of the
//! frame that built it counts as a row in view that changes, once the others are laid out.
//!
//! A handle's row call names the row to keep ([`RowGoal`]): at the viewport's top once the view
//! is there, and the target on the way there.

use std::cell::{Cell, RefCell};

use framebind_core::{MAX_DP, Signal, signal};

use super::heights::HeightIndex;
use crate::scroll::{LastMove, ScrollHook};

/// The furthest an item is looked for from the row it was in, in rows each way, when the items of
/// a keyed measured list change. An item that moved further is taken as gone.
pub(super) const MAX_ITEM_SEARCH_ROWS: usize = 1_000;

/// The row of `0..len` that holds now the item that was in row `row`, or when it is gone the
/// nearest one that was built below it, so the rows in view close up over the ones that went.
/// `was_row` tells the row an item was built in, by the row it is in now. Rows are looked at from
/// `row` outwards, at most [`MAX_ITEM_SEARCH_ROWS`] each way; `None` when neither is there.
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

/// The row at the viewport's top, or the one that was there before a scroll up.
#[derive(Clone, Copy)]
struct Anchor {
    row: usize,
    /// How far the viewport's top is into the row, in dp. Negative when the row starts below it:
    /// past the list's start, and after a scroll up that keeps the row.
    into: f64,
    /// The scroll offset the anchor was noted at, in dp.
    offset: f32,
}

impl Anchor {
    const START: Anchor = Anchor {
        row: 0,
        into: 0.0,
        offset: 0.0,
    };

    /// Where the viewport's top is in the content, in dp: where the offset has to be for the
    /// anchor to keep its place on screen.
    fn position(&self, index: &HeightIndex) -> f64 {
        index.top(self.row) + self.into
    }

    /// Takes the row at `position` dp.
    fn place(&mut self, index: &HeightIndex, position: f64) {
        self.row = index.row_at(position);
        self.into = position - index.top(self.row);
    }

    /// The view scrolled to `offset`: the position moves by the same distance. What it differed
    /// from the old offset stays, as it is a correction still to make; a difference no larger
    /// than `f32` rounding is held to the rounding at the new offset.
    ///
    /// The row stays the anchor when it starts below the viewport's top now and less than
    /// `keep_within` dp below it; otherwise the row at the top is.
    fn scroll_to(&mut self, index: &HeightIndex, offset: f32, keep_within: f64) {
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
        if self.into >= 0.0 || -self.into >= keep_within {
            self.place(index, position);
        }
    }
}

/// The row a handle's row call brings to the viewport's top.
#[derive(Clone, Copy)]
struct RowGoal {
    row: usize,
    /// The row's top in dp, as the view was told it last.
    top: f32,
}

/// The anchor of one measured list, the row its last row call asked for, and the view it keeps
/// them in.
pub(super) struct Anchoring {
    hook: ScrollHook,
    anchor: Cell<Anchor>,
    goal: Cell<Option<RowGoal>>,
    /// Bumped (in place) when the view has to be corrected: the effect that does it reads it.
    owed: Signal<u64>,
    /// Counts the row calls: the rows' keys read it, so they run in the flush after one.
    row_calls: Signal<u64>,
    /// The row calls the keys have seen.
    calls_seen: Cell<u64>,
    /// How many rows are built and not laid out so far.
    waiting: Cell<usize>,
    /// The rows built, `first..end`, as the keys read them last.
    built: Cell<(usize, usize)>,
}

impl Anchoring {
    /// Anchored at the start, in no view. Makes two signals in the current scope.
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
        }
    }

    /// The hook the list's view binds.
    pub(super) fn hook(&self) -> ScrollHook {
        self.hook.clone()
    }

    /// A row was built: it waits for its first height.
    pub(super) fn row_built(&self) {
        self.waiting.set(self.waiting.get() + 1);
    }

    /// A built row got its first height, or went before it did.
    pub(super) fn row_arrived(&self) {
        self.waiting.set(self.waiting.get() - 1);
    }

    /// The rows built are `first..end` from now on.
    pub(super) fn set_built(&self, range: (usize, usize)) {
        self.built.set(range);
    }

    /// Makes the row at the viewport's top the anchor again after a scroll up that kept another,
    /// once every built row is laid out and that row is one of them. Between a correction and the
    /// next build it can be one not built, so the count of rows that wait is not enough.
    fn hand_over(&self, index: &HeightIndex) {
        let mut anchor = self.anchor.get();
        if anchor.into >= 0.0 || anchor.row == 0 || self.waiting.get() > 0 {
            return;
        }
        let position = anchor.position(index);
        let (first, end) = self.built.get();
        if (first..end).contains(&index.row_at(position)) {
            anchor.place(index, position);
            self.anchor.set(anchor);
        }
    }

    /// Notes the anchor where the view is now. Called before every change of `index`, before a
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
                    into: 0.0,
                    offset,
                };
            }
            _ => {
                let keeps = offset > 0.0 || last_move == LastMove::Page;
                let keep_within = if keeps { self.hook.viewport() } else { 0.0 };
                anchor.scroll_to(index, offset, f64::from(keep_within));
            }
        }
        self.anchor.set(anchor);
    }

    /// The anchor row, when it starts below the viewport's top (see the module doc).
    pub(super) fn row_below_top(&self) -> Option<usize> {
        let anchor = self.anchor.get();
        (anchor.into < 0.0).then_some(anchor.row)
    }

    /// Row `row` of `index` took a height `change` dp more than it counted, the `first` since it
    /// was built or a later one. Returns whether the view has to be corrected for it
    /// ([`Anchoring::owe`]).
    ///
    /// A row call's row is kept at the top, or as near as the range allows, while the rows built
    /// there are laid out. At rest there, a later height is the app's doing, and the view keeps
    /// its anchor as anywhere else.
    pub(super) fn row_changed(&self, row: usize, change: f64, first: bool) -> bool {
        if !first && !self.hook.moves_by_itself() {
            self.goal.set(None);
        }
        (row < self.anchor.get().row && change != 0.0) || self.goal.get().is_some()
    }

    /// `index` holds row `row`'s laid-out height. When that is the anchor and it ends above the
    /// viewport's top (it became shorter, or it took the place of a taller item that went), the
    /// row that covers the top is the anchor from here on.
    pub(super) fn row_laid_out(&self, index: &HeightIndex, row: usize) {
        let mut anchor = self.anchor.get();
        if row == anchor.row && anchor.into >= f64::from(index.height(row)) {
            anchor.place(index, anchor.position(index));
            self.anchor.set(anchor);
        }
    }

    /// `index` holds another count of rows. Call with the position noted before it
    /// ([`Anchoring::position`]).
    pub(super) fn count_changed(&self, index: &HeightIndex, position: f64) {
        let mut anchor = self.anchor.get();
        if anchor.row >= index.len() {
            anchor.place(index, position);
            self.anchor.set(anchor);
        }
        let called = self.row_calls.get_untracked() != self.calls_seen.get();
        let kept = called || self.hook.moves_by_itself();
        self.goal
            .set(self.goal.get().filter(|g| kept && g.row < index.len()));
    }

    /// Where the viewport's top is in `index`, in dp.
    pub(super) fn position(&self, index: &HeightIndex) -> f64 {
        self.anchor.get().position(index)
    }

    /// Asks for a correction in the next round of this flush. Call with no borrow of the index
    /// held.
    pub(super) fn owe(&self) {
        self.owed.update(|n| *n = n.wrapping_add(1));
    }

    /// Makes the running effect run again when a correction is owed.
    pub(super) fn track_owed(&self) {
        self.owed.get();
    }

    /// A row call asks for row `row`, whose top lies at `top` dp: the view goes there next.
    pub(super) fn call_row(&self, row: usize, top: f32) {
        self.goal.set(Some(RowGoal { row, top }));
        self.row_calls.update(|n| *n = n.wrapping_add(1));
    }

    /// Whether a row call came since the last time this was asked. Tracked: the running effect
    /// runs again after one.
    pub(super) fn take_row_call(&self) -> bool {
        let calls = self.row_calls.get();
        self.calls_seen.replace(calls) != calls
    }

    /// The anchor row, when its item is to be kept: not at the list's start, where a row put in
    /// above shows.
    pub(super) fn kept_row(&self) -> Option<usize> {
        let anchor = self.anchor.get();
        (anchor.offset > 0.0).then_some(anchor.row)
    }

    /// The anchor's item, or the one that takes its place, is in row `row` now, and the row a row
    /// call goes to moved with it.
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

    /// Moves the view so that the anchor has the place on screen it was noted at, and so that a
    /// row call's row is the target. `index` gives the borrow for each read: none is held while
    /// the view is moved.
    pub(super) fn correct(&self, index: &RefCell<HeightIndex>) {
        let (by, content, goal) = {
            let index = index.borrow();
            self.note(&index);
            let goal = self.goal.get().map(|g| RowGoal {
                top: index.top(g.row) as f32,
                ..g
            });
            let anchor = self.anchor.get();
            let by = anchor.position(&index) as f32 - anchor.offset;
            (by, (index.total() as f32).min(MAX_DP), goal)
        };
        if by == 0.0 && goal.is_none() {
            return;
        }
        self.hook.correct(by, content, goal.map(|g| g.top));
        self.goal.set(goal);
        self.settle(&index.borrow());
    }

    /// The view was corrected: the anchor is at its offset now. Where that is not the anchor's
    /// place (the range ended before it, or a jump of the app's waits), the anchor is the row
    /// there.
    fn settle(&self, index: &HeightIndex) {
        let Some(offset) = self.hook.offset() else {
            return;
        };
        let mut anchor = self.anchor.get();
        anchor.offset = offset;
        if (anchor.position(index) - f64::from(offset)).abs() > rounding(offset) {
            anchor.place(index, f64::from(offset));
        }
        self.anchor.set(anchor);
    }
}
