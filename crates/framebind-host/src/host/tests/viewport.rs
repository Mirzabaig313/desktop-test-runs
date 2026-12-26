//! The checked step from a window's size and scale to `App::set_viewport`.

use crate::host::viewport::{
    MAX_DISPLAY_SCALE, MAX_SURFACE_SIDE_PX, MIN_DISPLAY_SCALE, Viewport, viewport_from_window,
};

/// The largest side, as the window size an OS reports it.
const MAX_SIDE: i32 = MAX_SURFACE_SIDE_PX as i32;

#[test]
fn a_window_within_the_bounds_passes() {
    assert_eq!(
        viewport_from_window(1_024, 720, 1.5),
        Some(Viewport {
            width_px: 1_024,
            height_px: 720,
            scale: 1.5,
        })
    );
    // The bounds themselves pass.
    assert_eq!(
        viewport_from_window(1, MAX_SIDE, MIN_DISPLAY_SCALE),
        Some(Viewport {
            width_px: 1,
            height_px: MAX_SURFACE_SIDE_PX,
            scale: MIN_DISPLAY_SCALE,
        })
    );
    assert!(viewport_from_window(MAX_SIDE, 1, MAX_DISPLAY_SCALE).is_some());
}

#[test]
fn a_non_finite_scale_is_refused() {
    for scale in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(viewport_from_window(800, 600, scale), None, "{scale}");
    }
}

#[test]
fn a_scale_outside_the_range_is_refused() {
    for scale in [
        0.0,
        -1.0,
        MIN_DISPLAY_SCALE / 2.0,
        MAX_DISPLAY_SCALE * 1.01,
        f32::MAX,
    ] {
        assert_eq!(viewport_from_window(800, 600, scale), None, "{scale}");
    }
}

#[test]
fn a_side_above_the_bound_is_refused() {
    assert_eq!(viewport_from_window(MAX_SIDE + 1, 600, 1.0), None);
    assert_eq!(viewport_from_window(800, MAX_SIDE + 1, 1.0), None);
    assert_eq!(viewport_from_window(i32::MAX, i32::MAX, 1.0), None);
}

#[test]
fn a_zero_side_is_refused() {
    assert_eq!(viewport_from_window(0, 600, 1.0), None);
    assert_eq!(viewport_from_window(800, 0, 1.0), None);
}

#[test]
fn a_negative_side_is_refused() {
    assert_eq!(viewport_from_window(-1, 600, 1.0), None);
    assert_eq!(viewport_from_window(800, i32::MIN, 1.0), None);
}
