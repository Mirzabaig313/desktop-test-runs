//! The height index of a list whose rows have different heights: each row is measured (its
//! laid-out height, set once the row was built) or takes the estimate (the app's row height),
//! and the index answers the top of a row and the row at an offset in O(log n).
//!
//! It is a Fenwick tree of `f64` sums over each row's height minus the estimate, beside the
//! rows' `f32` heights: 12 bytes a row. Row `i`'s top is `i × estimate` plus the sum of the
//! differences above it, so an unmeasured row adds nothing to the tree and rows added at the
//! end cost no sum but the few nodes whose range reaches back over the old end. The tree's
//! node `k` (1-based) holds the sum over rows `k - lowbit(k) .. k` (0-based, end excluded),
//! stored at `deltas[k - 1]`.
//!
//! Reads and sets make no heap operation. Only growing past the room held allocates: the room
//! doubles, up to [`MAX_MEASURED_ROWS`], and a shrink keeps it until the index is dropped.
//!
//! Heights are kept by index, not by item: after rows are inserted or removed, a row's stored
//! height belongs to whatever item now has its index, until that row is measured again.

use std::fmt;

use framebind_core::MAX_DP;

/// The most rows a height index holds, 1,048,576: a list of a million rows fits, and the full
/// index takes about 12.6 MB at 12 bytes a row. The rows past it are cut:
/// [`HeightIndex::set_len`] holds this many and returns the count of the rest.
pub(super) const MAX_MEASURED_ROWS: usize = 1 << 20;

/// The stored height of a row not measured: it takes the estimate. A measured height is never
/// negative ([`clamp_height`]).
const UNMEASURED: f32 = -1.0;

/// The heights of a list's rows, measured or estimated, with their sums: see the module doc.
pub(super) struct HeightIndex {
    /// The height of a row not measured, in dp.
    estimate: f32,
    /// Each row's measured height in dp, or [`UNMEASURED`].
    heights: Vec<f32>,
    /// The Fenwick tree of each row's height minus the estimate.
    deltas: Vec<f64>,
    /// How many rows of `heights` are measured.
    measured: usize,
}

/// A height kept in `0..=MAX_DP`: NaN and negatives are 0, larger values and infinity
/// `MAX_DP`.
fn clamp_height(h: f32) -> f32 {
    if h.is_nan() {
        0.0
    } else {
        h.clamp(0.0, MAX_DP)
    }
}

impl HeightIndex {
    /// An empty index whose rows not measured are `estimate` dp tall (NaN and negatives are 0,
    /// larger values than [`MAX_DP`] are `MAX_DP`).
    pub(super) fn new(estimate: f32) -> Self {
        HeightIndex {
            estimate: clamp_height(estimate),
            heights: Vec::new(),
            deltas: Vec::new(),
            measured: 0,
        }
    }

    /// The count of rows held.
    pub(super) fn len(&self) -> usize {
        self.heights.len()
    }

    /// The count of rows measured.
    #[cfg(test)]
    pub(super) fn measured_count(&self) -> usize {
        self.measured
    }

    /// Makes the index hold `len` rows, at most [`MAX_MEASURED_ROWS`], and returns how many
    /// of `len` it cut. Rows added at the end take the estimate; rows past the new end are
    /// dropped with their heights, so growing again brings them back as the estimate. Only
    /// growth past the room held allocates.
    pub(super) fn set_len(&mut self, len: usize) -> usize {
        let held = len.min(MAX_MEASURED_ROWS);
        let old = self.len();
        if held < old {
            let dropped = &self.heights[held..];
            self.measured -= dropped.iter().filter(|&&h| h != UNMEASURED).count();
            self.heights.truncate(held);
            self.deltas.truncate(held);
        } else if held > old {
            self.grow(held);
        }
        len - held
    }

    /// Adds estimated rows up to `len`. A new node's range reaches back over the old end only
    /// when its own lowest bit spans it; that node takes the sum of the old nodes that cover
    /// the old rows of its range (the old end's chain, down to the range's start), and every
    /// other new node is 0.
    fn grow(&mut self, len: usize) {
        let old = self.len();
        if self.heights.capacity() < len || self.deltas.capacity() < len {
            let room = len.max(2 * self.heights.capacity()).min(MAX_MEASURED_ROWS);
            self.heights.reserve_exact(room - old);
            self.deltas.reserve_exact(room - old);
        }
        self.heights.resize(len, UNMEASURED);
        for k in old + 1..=len {
            let start = k & (k - 1);
            let mut sum = 0.0;
            let mut j = old;
            while j > start {
                sum += self.deltas[j - 1];
                j &= j - 1;
            }
            self.deltas.push(sum);
        }
    }

    /// The height of a row not measured, in dp.
    pub(super) fn estimate(&self) -> f32 {
        self.estimate
    }

    /// Whether row `i` was measured. A row past the end was not.
    pub(super) fn is_measured(&self, i: usize) -> bool {
        self.heights.get(i).is_some_and(|&h| h != UNMEASURED)
    }

    /// Row `i`'s height in dp: measured, or the estimate. 0 for a row past the end.
    pub(super) fn height(&self, i: usize) -> f32 {
        match self.heights.get(i) {
            Some(&h) if h == UNMEASURED => self.estimate,
            Some(&h) => h,
            None => 0.0,
        }
    }

    /// Sets row `i`'s measured height (NaN and negatives are 0, larger values than [`MAX_DP`]
    /// are `MAX_DP`) and returns the change in dp, which moves the top of every row below it.
    /// A row past the end is not held: nothing changes and the change is 0.
    pub(super) fn set(&mut self, i: usize, height: f32) -> f64 {
        let len = self.len();
        if i >= len {
            return 0.0;
        }
        let height = clamp_height(height);
        let old = self.heights[i];
        if old == UNMEASURED {
            self.measured += 1;
        }
        self.heights[i] = height;
        let old = if old == UNMEASURED {
            self.estimate
        } else {
            old
        };
        let change = f64::from(height) - f64::from(old);
        let mut k = i + 1;
        while k <= len {
            self.deltas[k - 1] += change;
            k += k.isolate_lowest_one();
        }
        change
    }

    /// The top of row `i` in dp: the sum of the heights of the rows above it. `top(len())`,
    /// and any `i` past it, is the total.
    pub(super) fn top(&self, i: usize) -> f64 {
        let k = i.min(self.len());
        // The nodes are summed from the highest bit of `k` down, in the order `row_at` adds
        // them, so the two agree to the last bit.
        let mut sum = 0.0;
        let (mut at, mut rest) = (0, k);
        while rest != 0 {
            let bit = rest.isolate_highest_one();
            at += bit;
            sum += self.deltas[at - 1];
            rest -= bit;
        }
        k as f64 * f64::from(self.estimate) + sum
    }

    /// The sum of every row's height in dp.
    pub(super) fn total(&self) -> f64 {
        self.top(self.len())
    }

    /// The row that covers `offset` dp: the first row whose bottom lies below it (a row of no
    /// height covers nothing; the row after it covers its top). An offset above the top (or
    /// NaN) is row 0, one at or past the end the last row; 0 when the index is empty.
    pub(super) fn row_at(&self, offset: f64) -> usize {
        let len = self.len();
        if len == 0 {
            return 0;
        }
        let estimate = f64::from(self.estimate);
        // The most rows whose heights sum to `offset` or less; every height is at least 0, so
        // the sums only grow and the descent over the tree's bits finds it.
        let (mut rows, mut sum) = (0, 0.0);
        let mut bit = len.isolate_highest_one();
        while bit != 0 {
            let next = rows + bit;
            if next <= len {
                let next_sum = sum + self.deltas[next - 1];
                if next as f64 * estimate + next_sum <= offset {
                    rows = next;
                    sum = next_sum;
                }
            }
            bit >>= 1;
        }
        rows.min(len - 1)
    }

    /// The rows the index holds room for without allocating.
    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.heights.capacity().min(self.deltas.capacity())
    }
}

/// Counts only: a row's height can tell its line count, which comes from its text.
impl fmt::Debug for HeightIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeightIndex")
            .field("rows", &self.len())
            .field("measured", &self.measured)
            .finish()
    }
}
