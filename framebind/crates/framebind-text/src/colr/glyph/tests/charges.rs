//! The cost of whole glyphs, worked out by hand. `colr/tests/charges.rs` has each pass.

use super::hostile::{Hostile, linear};
use super::*;
use crate::test_support::with_wght_axis;

/// What "H" of `font`, `width` x 12 px at 10 px an em, costs in outlines and in passes.
fn costs(font: &Model, width: u32) -> (u64, u64) {
    let work = ColorWork::new(u64::MAX, u64::MAX);
    let mut scratch = OutlineScratch::default();
    let h = latin_glyph('H');
    let drawn = draw_within(font, h, 10.0, &mut scratch, Records::Graph, &work);
    assert!(
        matches!(drawn, ColrGlyph::Drawn { w, h: 12, .. } if w == width),
        "{drawn:?}"
    );
    (
        u64::MAX - work.outlines.left(),
        u64::MAX - work.passes.left(),
    )
}

/// Five paints: two runs of layers, a move, the outline and `color`.
fn em_of(color: &[u8]) -> Hostile {
    Hostile::em("one em", color)
}

/// Five paints at 60 each.
const WALK: u64 = 300;
/// 12 x 12 px at 6.
const CANVAS: u64 = 864;
/// 100 px and 10 rows, 260 quarters.
const CLIP: u64 = 65;
/// The solid paint of it, 460 quarters.
const PAINT: u64 = 115;
/// Four points at 15, one contour at 12 and one part at 90.
const READ: u64 = 162;
/// Filling the em: a line at 11 up each side with 10 steps at 5, and one along the top, which is
/// one step. The one along the bottom is below the last row.
const FILL: u64 = 138;

#[test]
fn a_glyph_costs_its_walk_and_canvas() {
    // With a box in the font it is walked once, within a clip of that box, which is filled too.
    let boxed = em_of(&SOLID).boxed().font(1);
    let passes = WALK + CANVAS + CLIP + CLIP + PAINT;
    assert_eq!(costs(&boxed, 12), (READ + 2 * FILL, passes));
}

#[test]
fn finding_the_box_costs_a_walk() {
    // Its outline starts a part of a pixel right of the pen, so the box found is a column wider:
    // 156 px at 6, a clip of 110 px and 10 rows, 270 quarters, and its paint, 490.
    let unboxed = em_of(&SOLID).font(1);
    let passes = 2 * WALK + 936 + 68 + 123;
    assert_eq!(costs(&unboxed, 13), (2 * READ + FILL, passes));
}

#[test]
fn a_glyph_costs_its_stops() {
    // 10 stops at 8 in the walk. Each of the 100 px takes 19 and two halvings at 7.
    let font = em_of(&linear(10)).boxed().font(1);
    let passes = WALK + 80 + CANVAS + CLIP + CLIP + 890;
    assert_eq!(costs(&font, 12), (READ + 2 * FILL, passes));
}

#[test]
fn a_variable_glyph_costs_its_deltas() {
    // A solid paint whose alpha varies, with no variation store: six deltas at 128 each.
    let varying = [3, 0, 0, 0x40, 0, 0, 0, 0, 0];
    let font = em_of(&varying)
        .boxed()
        .font_over(&with_wght_axis(100, 400, 900), 1);
    let passes = WALK + CANVAS + CLIP + CLIP + PAINT;
    assert_eq!(costs(&font, 12).1, passes, "the default weight");
    let bold = crate::weight::instance(&font, 900);
    assert_eq!(costs(&bold, 12).1, passes + 768);
}
