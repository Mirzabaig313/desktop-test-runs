use super::*;
use crate::scene::NO_CLIP;
use crate::testing::reference::shaders::outside_clip;

/// The Poco's surface in px (stage 0's scene set, `Config`).
const POCO: Size = Size { w: 1268, h: 2756 };

/// A wide, one pixel high surface, for the tests that read columns only.
fn row_surface(width: u32) -> Size {
    Size { w: width, h: 1 }
}

/// Whether `snapped` holds pixel `(x, y)`.
fn snapped_holds(snapped: &PixelRect, x: u32, y: u32) -> bool {
    snapped.columns().contains(&x) && snapped.rows().contains(&y)
}

/// Fails unless, for every pixel of `xs` by `ys`, `snap_clip` keeps it exactly when
/// `outside_clip` keeps the pixel's centre.
fn assert_matches_the_test(clip: [f32; 4], surface: Size, xs: Range<u32>, ys: Range<u32>) {
    let snapped = snap_clip(clip, surface);
    for y in ys {
        for x in xs.clone() {
            let kept_by_test = !outside_clip([x as f32 + 0.5, y as f32 + 0.5], clip);
            assert_eq!(
                snapped_holds(&snapped, x, y),
                kept_by_test,
                "clip {clip:?}, pixel ({x}, {y}), snapped {snapped:?}"
            );
        }
    }
}

/// The columns around `k`, clipped to `width`.
fn around(k: u32, width: u32) -> Range<u32> {
    k.saturating_sub(2)..(k + 3).min(width)
}

#[test]
fn the_snap_keeps_centres_inside_the_clip() {
    let surface = Size { w: 12, h: 12 };
    let clips = [
        [0.0, 0.0, 12.0, 12.0],
        [1.0, 1.0, 4.0, 4.0],
        [1.5, 2.5, 4.0, 4.5],
        [1.25, 2.75, 3.5, 0.5],
        [2.4, 2.6, 5.1, 5.9],
        [-3.0, -3.0, 8.5, 8.5],
        [7.5, 7.5, 40.0, 40.0],
    ];
    for clip in clips {
        assert_matches_the_test(clip, surface, 0..12, 0..12);
    }
}

#[test]
fn a_left_half_pixel_edge_is_kept() {
    let snapped = snap_clip([2.5, 0.0, 3.0, 1.0], row_surface(10));
    assert_eq!(snapped.columns(), 2..5);
}

#[test]
fn a_right_half_pixel_edge_is_dropped() {
    let snapped = snap_clip([0.0, 0.0, 2.5, 1.0], row_surface(10));
    assert_eq!(snapped.columns(), 0..2);
}

/// The half pixel `k + 0.5` and its two `f32` neighbours, each as the left edge and as the
/// right edge of a clip that starts at 0, on columns and on rows, against the clip test on the
/// pixels around `k`.
fn assert_half_pixel_neighbours(k: u32, surface: Size) {
    let half = k as f32 + 0.5;
    for edge in [half, half.next_up(), half.next_down()] {
        for clip in [
            [edge, 0.0, 50.0, 1.0],
            [0.0, 0.0, edge, 1.0],
            [0.0, edge, 1.0, 50.0],
            [0.0, 0.0, 1.0, edge],
        ] {
            assert_matches_the_test(clip, surface, around(k, surface.w), 0..1);
            assert_matches_the_test(clip, surface, 0..1, around(k, surface.h));
        }
    }
}

#[test]
fn one_ulp_either_side_of_half_pixels() {
    for k in 0..=POCO.h {
        assert_half_pixel_neighbours(k, POCO);
    }
    // Where `f32` steps by 2^-10 (8,192 and up), on the largest surface the crate targets.
    let widest = Size {
        w: 16_384,
        h: 16_384,
    };
    for k in (8_190..=8_194).chain(16_318..=16_383) {
        assert_half_pixel_neighbours(k, widest);
    }
}

#[test]
fn the_right_edge_uses_the_rounded_sum() {
    // At 8,192 an f32 steps by 2^-10. The exact sum is a quarter step past the half pixel
    // 8,192.5, so the f32 sum is 8,192.5 itself, and the shader drops the centre 8,192.5 while
    // the exact sum would keep it.
    let (x, w) = (8_190.25_f32, 2.25_f32 + 2.0_f32.powi(-12));
    let rounded = x + w;
    assert_eq!(
        rounded, 8_192.5,
        "the premise: the f32 sum is the half pixel"
    );
    assert!(
        f64::from(x) + f64::from(w) > 8_192.5,
        "the premise: the exact sum is past it"
    );
    let surface = row_surface(16_384);
    let clip = [x, 0.0, w, 1.0];
    assert_eq!(snap_clip(clip, surface).columns(), 8_190..8_192);
    assert_matches_the_test(clip, surface, 8_185..8_195, 0..1);
}

#[test]
fn a_clip_narrower_than_a_centre_is_empty() {
    for clip in [
        [2.6, 2.6, 0.3, 0.3],
        [2.1, 2.1, 0.3, 0.3],
        [2.5, 2.5, 0.0, 0.0],
    ] {
        let snapped = snap_clip(clip, Size { w: 10, h: 10 });
        assert!(snapped.is_empty(), "{clip:?} gave {snapped:?}");
        assert_matches_the_test(clip, Size { w: 10, h: 10 }, 0..10, 0..10);
    }
}

#[test]
fn nan_and_negative_clips_are_empty() {
    let surface = Size { w: 10, h: 10 };
    for clip in [
        [f32::NAN, 0.0, 5.0, 5.0],
        [0.0, f32::NAN, 5.0, 5.0],
        [0.0, 0.0, f32::NAN, 5.0],
        [0.0, 0.0, 5.0, f32::NAN],
        [f32::NEG_INFINITY, 0.0, f32::INFINITY, 5.0],
        [0.0, 0.0, -5.0, 5.0],
        [0.0, 0.0, 5.0, -5.0],
        [9.0, 9.0, -3.0, -3.0],
    ] {
        assert_eq!(snap_clip(clip, surface), PixelRect::EMPTY, "{clip:?}");
    }
}

#[test]
fn the_snap_stays_inside_the_surface() {
    let surface = Size { w: 64, h: 32 };
    let whole = PixelRect {
        x: 0,
        y: 0,
        w: 64,
        h: 32,
    };
    assert_eq!(snap_clip(NO_CLIP.to_array(), surface), whole);
    assert_eq!(snap_clip([-1e30, -1e30, 3e30, 3e30], surface), whole);
    assert_eq!(
        snap_clip([0.0, 0.0, f32::INFINITY, f32::INFINITY], surface),
        whole
    );
    // Partly outside on the left and top, and wholly outside on the right.
    let snapped = snap_clip([-10.0, -10.0, 20.0, 20.0], surface);
    assert_eq!((snapped.columns(), snapped.rows()), (0..10, 0..10));
    assert!(snap_clip([100.0, 0.0, 5.0, 5.0], surface).is_empty());
    assert!(snap_clip([0.0, 40.0, 5.0, 5.0], surface).is_empty());
    // A clip reaching past the right and bottom edges stops at them; its half pixel left and
    // top edges keep the pixel whose centre is on them.
    let snapped = snap_clip([60.5, 30.5, 100.0, 100.0], surface);
    assert_eq!((snapped.columns(), snapped.rows()), (60..64, 30..32));
}

/// Steps of 1/64 px, which an f32 holds exactly up to 2^18.
const STEP_PX: f32 = 1.0 / 64.0;

#[test]
fn the_snap_matches_outside_clip_everywhere() {
    let surface = Size { w: 64, h: 1 };
    let edges = |from: f32, count: u32| (0..count).map(move |i| from + i as f32 * STEP_PX);
    // Every left edge from 2 px left of the row to 2 px past it, with widths that end inside,
    // on and past the row.
    for x in edges(-2.0, 66 * 64) {
        for w in [0.0, STEP_PX, 0.5, 1.0, 3.25, 70.0] {
            assert_matches_the_test([x, 0.0, w, 1.0], surface, 0..64, 0..1);
        }
    }
    // Every right edge, from three left edges.
    for x in [0.0, 0.25, 1.5] {
        for w in edges(-2.0, 66 * 64) {
            assert_matches_the_test([x, 0.0, w, 1.0], surface, 0..64, 0..1);
        }
    }
    // The same where f32 is coarsest on a real surface: the last 64 px of a 16,384 px row.
    let wide = row_surface(16_384);
    let last = 16_384 - 64;
    for x in edges(last as f32 - 2.0, 66 * 64) {
        for w in [0.0, STEP_PX, 0.5, 3.25, 70.0] {
            assert_matches_the_test([x, 0.0, w, 1.0], wide, last..16_384, 0..1);
        }
    }
    for x in [last as f32, last as f32 + 0.25, last as f32 + 1.5] {
        for w in edges(-2.0, 66 * 64) {
            assert_matches_the_test([x, 0.0, w, 1.0], wide, last..16_384, 0..1);
        }
    }
}
