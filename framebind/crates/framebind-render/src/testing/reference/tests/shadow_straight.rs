//! The shadow's fast path along straight edges, where a blurred rounded rectangle is a blurred
//! rectangle.

use super::shadow::{erf_f64, shadow_instance};
use super::*;
use crate::testing::reference::shaders::{four_samples, shadow_flat_outputs, shadow_shade};

/// A raised shadow's alphas in the light and dark themes. The fast path differs from the samples by
/// up to 1.07% of the coverage, so it stays within a level only up to these.
const THEME_ALPHAS: [f32; 2] = [52.0, 90.0];

/// In physical pixels: a card, a dialog panel, a narrow bar, a square and a pill, with sigmas from
/// sharp to a card's.
const HALF_SIZES: [[f32; 2]; 5] = [
    [179.0, 60.0],
    [120.0, 150.0],
    [30.0, 30.0],
    [100.0, 12.0],
    [60.0, 40.0],
];
const RADII: [f32; 4] = [0.0, 8.0, 44.0, 1000.0];
const SIGMAS: [f32; 4] = [1.0, 2.5, 6.875, 12.0];

fn grid() -> Vec<([f32; 2], f32, f32)> {
    let mut all = Vec::new();
    for half in HALF_SIZES {
        for radius in RADII {
            for sigma in SIGMAS {
                all.push((half, radius.min(half[0]).min(half[1]), sigma));
            }
        }
    }
    all
}

/// Relative to the shadow's centre, over the whole quad.
fn points(half: [f32; 2], sigma: f32, stride: f32) -> Vec<[f32; 2]> {
    let (reach_x, reach_y) = (half[0] + 3.0 * sigma, half[1] + 3.0 * sigma);
    let mut all = Vec::new();
    let mut y = -reach_y + 0.5;
    while y < reach_y {
        let mut x = -reach_x + 0.5;
        while x < reach_x {
            all.push([x, y]);
            x += stride;
        }
        y += stride;
    }
    all
}

/// Written from the description, not taken from the replica.
fn in_corner_zone(p: [f32; 2], half: [f32; 2], radius: f32, sigma: f32) -> bool {
    let reach = [
        half[0] - radius - 3.0 * sigma,
        half[1] - radius - 3.0 * sigma,
    ];
    p[0].abs() > reach[0] && p[1].abs() > reach[1]
}

/// Exact along each axis, in `f64`.
fn separable_f64(p: [f64; 2], half: [f64; 2], sigma: f64) -> f64 {
    let along = |x: f64, h: f64| {
        let k = 0.5f64.sqrt() / sigma;
        0.5 * (erf_f64((x + h) * k) - erf_f64((x - h) * k))
    };
    along(p[0], half[0]) * along(p[1], half[1])
}

fn replica_coverage(half: [f32; 2], radius: f32, sigma: f32, p: [f32; 2]) -> f32 {
    let bounds = rect(
        100.0 - half[0],
        100.0 - half[1],
        2.0 * half[0],
        2.0 * half[1],
    );
    let shadow = shadow_instance(bounds, radius, sigma);
    shadow_shade(&shadow_flat_outputs(&shadow), p)[3]
}

#[test]
fn a_straight_edge_is_the_exact_separable_blur() {
    let mut checked = 0;
    for (half, radius, sigma) in grid() {
        for p in points(half, sigma, 7.3) {
            if in_corner_zone(p, half, radius, sigma) {
                continue;
            }
            let want = separable_f64(
                [f64::from(p[0]), f64::from(p[1])],
                [f64::from(half[0]), f64::from(half[1])],
                f64::from(sigma),
            );
            let got = f64::from(replica_coverage(half, radius, sigma, p));
            assert!(
                (got - want).abs() < 2e-5,
                "half {half:?}, radius {radius}, sigma {sigma}, at {p:?}: {got} against {want}"
            );
            checked += 1;
        }
    }
    assert!(checked > 10_000, "only {checked} points were straight");
}

#[test]
fn the_fast_path_is_within_one_level_of_four_samples() {
    let mut worst: f32 = 0.0;
    for (half, radius, sigma) in grid() {
        for p in points(half, sigma, 3.1) {
            if in_corner_zone(p, half, radius, sigma) {
                continue;
            }
            let fast = replica_coverage(half, radius, sigma, p);
            let before = four_samples(p, sigma, radius, half);
            for alpha in THEME_ALPHAS {
                let levels = (fast - before).abs() * alpha;
                worst = worst.max(levels);
                assert!(
                    levels <= 1.0,
                    "half {half:?}, radius {radius}, sigma {sigma}, at {p:?}, alpha {alpha}: \
                     {levels} levels"
                );
            }
        }
    }
    // The fast path is in use.
    assert!(worst > 0.0, "the fast path is not in use");
}

#[test]
fn a_corner_zone_keeps_the_four_sample_value() {
    let mut checked = 0;
    for (half, radius, sigma) in grid() {
        for p in points(half, sigma, 3.1) {
            if !in_corner_zone(p, half, radius, sigma) {
                continue;
            }
            let got = replica_coverage(half, radius, sigma, p);
            let want = four_samples(p, sigma, radius, half);
            assert_eq!(
                got.to_bits(),
                want.to_bits(),
                "half {half:?}, radius {radius}, sigma {sigma}, at {p:?}"
            );
            checked += 1;
        }
    }
    assert!(
        checked > 10_000,
        "only {checked} points were in a corner zone"
    );
}

#[test]
fn the_four_sample_value_of_a_card_corner_is_unchanged() {
    // These bits pin the four-sample coverage in the corner zones.
    let (half, radius, sigma) = ([179.0, 60.0], 44.0, 6.875);
    let points = [
        [-170.5, 50.5],
        [160.5, -55.5],
        [150.5, 70.5],
        [-185.5, -60.5],
        [140.5, 40.5],
    ];
    for p in points {
        assert!(in_corner_zone(p, half, radius, sigma), "{p:?}");
    }
    let bits: Vec<u32> = points
        .iter()
        .map(|p| replica_coverage(half, radius, sigma, *p).to_bits())
        .collect();
    assert_eq!(
        bits,
        [1044600632, 1050270745, 1021417839, 965088937, 1065307320]
    );
}

#[test]
fn a_negative_height_shadow_takes_no_fast_path() {
    // The radius is limited to the half height, -1. The rectangle formula would give a negative
    // coverage where the four samples draw nothing.
    let shadow = shadow_instance(rect(0.0, 0.0, 40.0, -2.0), 2.0, 0.5);
    let varying = shadow_flat_outputs(&shadow);
    for p in [[0.5, 0.5], [10.5, 1.5], [-15.5, -0.5]] {
        assert_eq!(shadow_shade(&varying, p)[3], 0.0, "{p:?}");
    }
}

#[test]
fn the_fast_path_keeps_its_exact_f32_result() {
    // These bits pin the order of the `f32` operations on the straight edges.
    let (half, radius, sigma) = ([179.0, 60.0], 44.0, 6.875);
    let points = [
        [0.5, 0.5],
        [100.5, -58.5],
        [-60.5, 76.5],
        [110.5, 10.5],
        [-100.5, -65.5],
    ];
    for p in points {
        assert!(!in_corner_zone(p, half, radius, sigma), "{p:?}");
    }
    let bits: Vec<u32> = points
        .iter()
        .map(|p| replica_coverage(half, radius, sigma, *p).to_bits())
        .collect();
    assert_eq!(
        bits,
        [1065353216, 1058411816, 1007122816, 1065353216, 1046019772]
    );
}
