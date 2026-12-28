//! The heights of rows of different height. A row counts at its measured height, or at the estimate
//! until it is measured. The top of a row and the row at an offset take O(log n).
//!
//! It is a Fenwick tree over each row's height minus the estimate, so unmeasured rows cost nothing.
//! Node `k` (from 1) holds the sum over the rows `k - lowbit(k) .. k` and is stored at `deltas[k -
//! 1]`. Only growth allocates.
//!
//! Heights belong to an index and not to an item: after an insert or a removal a row keeps the
//! height of the item that had its index, until it is measured again.

use std::fmt;

use framebind_core::MAX_DP;

/// The most rows an index holds. At 12 bytes a row it then takes about 12.6 MB.
pub(super) const MAX_MEASURED_ROWS: usize = 1 << 20;

/// Marks a row that takes the estimate. A measured height is never negative.
const UNMEASURED: f32 = -1.0;

/// See the module docs.
pub(super) struct HeightIndex {
    estimate: f32,
    /// In dp, or [`UNMEASURED`].
    heights: Vec<f32>,
    /// The Fenwick tree.
    deltas: Vec<f64>,
    measured: usize,
}

/// NaN is 0.
fn clamp_height(h: f32) -> f32 {
    if h.is_nan() {
        0.0
    } else {
        h.clamp(0.0, MAX_DP)
    }
}

impl HeightIndex {
    pub(super) fn new(estimate: f32) -> Self {
        HeightIndex {
            estimate: clamp_height(estimate),
            heights: Vec::new(),
            deltas: Vec::new(),
            measured: 0,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.heights.len()
    }

    #[cfg(test)]
    pub(super) fn measured_count(&self) -> usize {
        self.measured
    }

    /// Holds `len` rows, at most [`MAX_MEASURED_ROWS`], and returns how many it cut. Rows past a
    /// new end lose their heights.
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

    /// Adds estimated rows. A new node sums the old nodes that its range reaches back over.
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

    pub(super) fn estimate(&self) -> f32 {
        self.estimate
    }

    pub(super) fn is_measured(&self, i: usize) -> bool {
        self.heights.get(i).is_some_and(|&h| h != UNMEASURED)
    }

    /// Measured or estimated. 0 for a row past the end.
    pub(super) fn height(&self, i: usize) -> f32 {
        match self.heights.get(i) {
            Some(&h) if h == UNMEASURED => self.estimate,
            Some(&h) => h,
            None => 0.0,
        }
    }

    /// Sets the measured height of row `i` and returns the change in dp, which is 0 for a row past
    /// the end.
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

    /// The top of row `i`, in dp. The total for any `i` past the end.
    pub(super) fn top(&self, i: usize) -> f64 {
        let k = i.min(self.len());
        // Sums from the highest bit of `k` down, in the order of `row_at`, so the two agree to the
        // last bit.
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

    pub(super) fn total(&self) -> f64 {
        self.top(self.len())
    }

    /// The row at `offset` dp: the first whose bottom lies below it. Clamped to the first and the
    /// last row, and 0 when the index is empty.
    pub(super) fn row_at(&self, offset: f64) -> usize {
        let len = self.len();
        if len == 0 {
            return 0;
        }
        let estimate = f64::from(self.estimate);
        // Finds the most rows whose heights sum to `offset` or less.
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

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.heights.capacity().min(self.deltas.capacity())
    }
}

/// Counts only: a row's height can tell how long its text is.
impl fmt::Debug for HeightIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeightIndex")
            .field("rows", &self.len())
            .field("measured", &self.measured)
            .finish()
    }
}
