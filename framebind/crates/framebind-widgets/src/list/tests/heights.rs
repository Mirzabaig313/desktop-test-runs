//! The height index on its own: tops, the row at an offset, growing and shrinking, the bound,
//! the heap, and its `Debug`.

use framebind_core::MAX_DP;
use framebind_test::heap;

use super::super::heights::{HeightIndex, MAX_MEASURED_ROWS};

const ESTIMATE: f32 = 72.0;

fn index(len: usize) -> HeightIndex {
    let mut index = HeightIndex::new(ESTIMATE);
    assert_eq!(index.set_len(len), 0, "no row is cut below the bound");
    index
}

/// A fixed-seed generator (SplitMix64), so the property test sees the same heights every run.
struct Seeded(u64);

impl Seeded {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[test]
fn unmeasured_rows_take_the_estimate() {
    let index = index(5);
    assert_eq!(index.len(), 5);
    assert_eq!(index.measured_count(), 0);
    for i in 0..5 {
        assert_eq!(index.height(i), ESTIMATE);
        assert_eq!(index.top(i), i as f64 * f64::from(ESTIMATE));
    }
    assert_eq!(index.total(), 5.0 * f64::from(ESTIMATE));
}

#[test]
fn top_of_row_sums_heights_above_it() {
    let mut index = index(6);
    index.set(1, 10.0);
    index.set(3, 200.5);
    // 72, 10, 72, 200.5, 72, 72
    let tops = [0.0, 72.0, 82.0, 154.0, 354.5, 426.5];
    for (i, top) in tops.into_iter().enumerate() {
        assert_eq!(index.top(i), top, "row {i}");
    }
    assert_eq!(
        index.top(6),
        498.5,
        "the top past the last row is the total"
    );
    assert_eq!(index.total(), 498.5);
    assert_eq!(index.top(100), 498.5, "a top past the end is the total");
}

#[test]
fn row_at_offset_finds_the_covering_row() {
    let mut index = index(5);
    index.set(1, 10.0);
    index.set(2, 0.0);
    // Tops: 0, 72, 82, 82, 154; row 2 has no height.
    assert_eq!(index.row_at(-5.0), 0, "above the top is row 0");
    assert_eq!(index.row_at(f64::NAN), 0, "a NaN offset is the top");
    assert_eq!(index.row_at(0.0), 0);
    assert_eq!(index.row_at(71.9), 0);
    assert_eq!(index.row_at(72.0), 1, "a row's top belongs to that row");
    assert_eq!(index.row_at(81.0), 1);
    assert_eq!(
        index.row_at(82.0),
        3,
        "a row of no height covers nothing: the next row covers its top"
    );
    assert_eq!(index.row_at(153.9), 3);
    assert_eq!(index.row_at(154.0), 4);
}

#[test]
fn offset_past_the_end_finds_last_row() {
    let mut index = index(3);
    assert_eq!(index.row_at(216.0), 2, "the end itself");
    assert_eq!(index.row_at(1.0e12), 2);
    assert_eq!(index.row_at(f64::INFINITY), 2);
    assert_eq!(HeightIndex::new(ESTIMATE).row_at(10.0), 0, "an empty index");
    index.set(2, 0.0);
    assert_eq!(
        index.row_at(144.0),
        2,
        "a last row of no height is still the last"
    );
}

#[test]
fn setting_a_height_moves_later_tops_only() {
    let mut index = index(9);
    let before: Vec<f64> = (0..=9).map(|i| index.top(i)).collect();
    assert_eq!(index.set(4, 100.0), 28.0, "set returns the change");
    for (i, &top) in before.iter().enumerate() {
        // Rows 0 to 4 start at or above row 4's top; rows 5 to 9 (9 is the end) below it.
        let moved = if i <= 4 { 0.0 } else { 28.0 };
        assert_eq!(index.top(i), top + moved, "row {i}");
    }
    assert_eq!(index.height(4), 100.0);
    assert_eq!(index.measured_count(), 1);
    assert_eq!(
        index.set(4, 30.0),
        -70.0,
        "a second set changes from the first"
    );
    assert_eq!(index.top(9), before[9] - 42.0);
    assert_eq!(index.measured_count(), 1, "the same row counts once");
}

#[test]
fn bad_heights_are_kept_in_range() {
    let mut index = index(4);
    assert_eq!(index.set(0, f32::NAN), -72.0, "NaN is 0 dp");
    assert_eq!(index.height(0), 0.0);
    assert_eq!(index.set(1, -5.0), -72.0, "a negative height is 0 dp");
    assert_eq!(index.height(1), 0.0);
    index.set(2, f32::INFINITY);
    assert_eq!(index.height(2), MAX_DP, "an infinite height is MAX_DP");
    index.set(3, 2.0 * MAX_DP);
    assert_eq!(index.height(3), MAX_DP, "a height past MAX_DP is MAX_DP");
    assert_eq!(index.total(), 2.0 * f64::from(MAX_DP));
    let mut bad = HeightIndex::new(f32::NAN);
    bad.set_len(2);
    assert_eq!(bad.total(), 0.0, "a NaN estimate is 0 dp");
}

#[test]
fn set_past_the_end_changes_nothing() {
    let mut index = index(3);
    assert_eq!(index.set(3, 500.0), 0.0);
    assert_eq!(index.set(usize::MAX, 500.0), 0.0);
    assert_eq!(index.total(), 216.0);
    assert_eq!(index.measured_count(), 0);
    assert_eq!(index.height(7), 0.0, "a row past the end has no height");
}

#[test]
fn growing_len_adds_estimated_rows() {
    let mut index = index(5);
    index.set(0, 10.0);
    index.set(3, 20.0);
    index.set(4, 30.0);
    // 5 to 9 crosses the power of two 8, whose node covers rows 0 to 7.
    assert_eq!(index.set_len(9), 0);
    let heights = [10.0, 72.0, 72.0, 20.0, 30.0, 72.0, 72.0, 72.0, 72.0];
    let mut top = 0.0;
    for (i, h) in heights.into_iter().enumerate() {
        assert_eq!(index.top(i), top, "row {i}");
        assert_eq!(index.height(i), h, "row {i}");
        top += f64::from(h);
    }
    assert_eq!(index.total(), top);
    assert_eq!(index.measured_count(), 3);
    for i in 0..9 {
        assert_eq!(index.row_at(index.top(i)), i, "row {i}");
    }
}

#[test]
fn shrinking_len_drops_rows_past_end() {
    let mut index = index(10);
    index.set(2, 10.0);
    index.set(7, 10.0);
    index.set(9, 10.0);
    assert_eq!(index.set_len(5), 0);
    assert_eq!(index.len(), 5);
    assert_eq!(index.measured_count(), 1, "only row 2 is left measured");
    assert_eq!(index.total(), 4.0 * 72.0 + 10.0);
    assert_eq!(index.row_at(1.0e9), 4);
    assert_eq!(index.set_len(10), 0);
    for i in 5..10 {
        assert_eq!(
            index.height(i),
            ESTIMATE,
            "row {i} comes back as the estimate"
        );
    }
    assert_eq!(index.total(), 9.0 * 72.0 + 10.0);
    assert_eq!(index.measured_count(), 1);
}

#[test]
fn rows_past_the_bound_are_cut() {
    let mut index = HeightIndex::new(1.0);
    assert_eq!(
        index.set_len(MAX_MEASURED_ROWS + 5),
        5,
        "set_len says how many it cut"
    );
    assert_eq!(index.len(), MAX_MEASURED_ROWS);
    assert_eq!(index.total(), MAX_MEASURED_ROWS as f64);
    assert_eq!(
        index.set(MAX_MEASURED_ROWS, 50.0),
        0.0,
        "a cut row takes no height"
    );
    assert_eq!(index.row_at(f64::INFINITY), MAX_MEASURED_ROWS - 1);
    assert!(
        index.capacity() <= MAX_MEASURED_ROWS,
        "the index never holds room past the bound"
    );
    assert_eq!(index.set_len(usize::MAX), usize::MAX - MAX_MEASURED_ROWS);
    assert_eq!(
        index.set_len(MAX_MEASURED_ROWS),
        0,
        "the bound itself is held"
    );
}

#[test]
fn growth_keeps_room_within_the_bound() {
    let mut index = HeightIndex::new(1.0);
    index.set_len(MAX_MEASURED_ROWS / 2 + 1);
    index.set_len(MAX_MEASURED_ROWS / 2 + 2);
    let room = index.capacity();
    assert!(
        room <= MAX_MEASURED_ROWS,
        "doubling stops at the bound: {room}"
    );
    assert!(
        room > MAX_MEASURED_ROWS / 2 + 2,
        "growth by one row doubles the room"
    );
}

#[test]
fn reads_and_sets_touch_no_heap() {
    let mut index = index(10_000);
    let room = index.capacity();
    let (_, ops) = heap::count(|| {
        let mut sum = 0.0;
        for i in 0..100 {
            sum += index.set(i * 37, 50.0 + i as f32);
            sum += index.top(i * 91);
            sum += index.row_at(f64::from(i as u32) * 5_000.0) as f64;
            sum += f64::from(index.height(i));
        }
        sum += index.total() + index.len() as f64 + index.measured_count() as f64;
        assert_eq!(index.set_len(4_000), 0);
        assert_eq!(index.set_len(room), 0, "growing back within the room");
        sum
    });
    assert_eq!(
        ops, 0,
        "the index's reads, sets and regrowth within its room"
    );
}

#[test]
fn debug_prints_counts_only() {
    let mut index = index(3);
    index.set(1, 987.25);
    let text = format!("{index:?}");
    assert_eq!(text, "HeightIndex { rows: 3, measured: 1 }");
    assert!(!text.contains("987"), "no height is printed");
}

#[test]
fn random_heights_match_a_plain_prefix_sum() {
    const ROWS: usize = 10_000;
    let mut rng = Seeded(0x5EED_1234);
    let mut index = HeightIndex::new(ESTIMATE);
    let mut heights: Vec<f32> = Vec::new();
    // The list grows in uneven steps, now and then shrinks, and rows are measured between the
    // steps, so grown nodes cover measured rows. Heights are in steps of 1/64 dp up to 512 dp,
    // some 0 dp: their f64 sums are exact, so the sums are compared for equality.
    while heights.len() < ROWS {
        let len = if rng.below(5) == 0 {
            heights.len() - rng.below(heights.len() as u64 / 2 + 1) as usize
        } else {
            (heights.len() + 1 + rng.below(700) as usize).min(ROWS)
        };
        assert_eq!(index.set_len(len), 0);
        heights.resize(len, ESTIMATE);
        for _ in 0..len / 3 {
            let i = rng.below(len as u64) as usize;
            let h = rng.below(512 * 64) as f32 / 64.0;
            let change = index.set(i, h);
            assert_eq!(change, f64::from(h) - f64::from(heights[i]), "row {i}");
            heights[i] = h;
        }
        let sum: f64 = heights.iter().map(|&h| f64::from(h)).sum();
        assert_eq!(index.total(), sum, "{len} rows");
    }
    let mut top = 0.0_f64;
    for (i, &h) in heights.iter().enumerate() {
        assert_eq!(index.top(i), top, "row {i}");
        assert_eq!(index.height(i), h, "row {i}");
        if h > 0.0 {
            assert_eq!(index.row_at(top), i, "the top of row {i}");
            let middle = top + f64::from(h) / 2.0;
            assert_eq!(index.row_at(middle), i, "the middle of row {i}");
        }
        top += f64::from(h);
    }
    assert_eq!(index.total(), top);
}

#[test]
fn row_at_agrees_with_top_to_the_bit() {
    const ROWS: usize = 300_000;
    let mut rng = Seeded(0xB17_5EED);
    let mut index = index(ROWS);
    // Heights in steps of 1/97.3 dp, none 0: their sums round, so only the same order of adding
    // in `top` and `row_at` keeps a row's top inside that row.
    let mut sum = 0.0_f64;
    for i in 0..ROWS {
        let h = (1 + rng.below(50_000)) as f32 / 97.3;
        // Set twice, so the nodes carry the rounding of an update too.
        index.set(i, h * 3.3);
        index.set(i, h);
        sum += f64::from(h);
    }
    assert!(
        (index.total() - sum).abs() < 1.0e-6,
        "{} against {sum}",
        index.total()
    );
    for i in 0..ROWS {
        assert_eq!(index.row_at(index.top(i)), i, "the top of row {i}");
    }
}
