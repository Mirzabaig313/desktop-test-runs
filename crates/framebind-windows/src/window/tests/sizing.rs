use framebind_host::host::viewport::{MAX_SURFACE_SIDE_PX, Viewport};

use super::super::sizing::{Sizing, client_px, fitted};

fn viewport(width_px: u32, height_px: u32, scale: f32) -> Option<Viewport> {
    Some(Viewport {
        width_px,
        height_px,
        scale,
    })
}

#[test]
fn a_size_is_told_once() {
    let mut sizing = Sizing::new(96);
    assert_eq!(sizing.take_change(), None, "no size so far");
    sizing.resized(800, 600);
    assert_eq!(sizing.take_change(), viewport(800, 600, 1.0));
    sizing.resized(800, 600);
    assert_eq!(sizing.take_change(), None);
}

#[test]
fn a_size_and_a_scale_are_one_change() {
    let mut sizing = Sizing::new(96);
    sizing.resized(800, 600);
    sizing.take_change();
    sizing.rescaled(1.5);
    sizing.resized(1_200, 900);
    assert_eq!(sizing.take_change(), viewport(1_200, 900, 1.5));
    assert_eq!(sizing.take_change(), None);
}

#[test]
fn a_scale_alone_is_a_change() {
    let mut sizing = Sizing::new(144);
    sizing.resized(800, 600);
    assert_eq!(sizing.take_change(), viewport(800, 600, 1.5));
    sizing.rescaled(2.0);
    assert_eq!(sizing.take_change(), viewport(800, 600, 2.0));
}

#[test]
fn a_size_out_of_range_is_never_told() {
    let mut sizing = Sizing::new(96);
    sizing.resized(800, 600);
    sizing.take_change();
    let past = i32::try_from(MAX_SURFACE_SIDE_PX).expect("small") + 1;
    for (width, height) in [(0, 600), (800, 0), (past, 600), (800, past), (-1, 600)] {
        sizing.resized(width, height);
        assert_eq!(sizing.take_change(), None, "{width} by {height}");
    }
    sizing.resized(800, 600);
    assert_eq!(sizing.take_change(), None, "the size it was told last");
}

#[test]
fn a_bad_dpi_at_start_is_unscaled() {
    for dpi in [0, 23, 1_537, u32::MAX] {
        let mut sizing = Sizing::new(dpi);
        sizing.resized(800, 600);
        assert_eq!(sizing.take_change(), viewport(800, 600, 1.0), "{dpi}");
    }
}

#[test]
fn a_drawing_area_follows_the_scale() {
    assert_eq!(client_px((1_024, 720), 96), (1_024, 720));
    assert_eq!(client_px((1_024, 720), 144), (1_536, 1_080));
    assert_eq!(client_px((300, 201), 120), (375, 251));
    assert_eq!(client_px((1_024, 720), 0), (1_024, 720));
}

#[test]
fn a_window_is_no_larger_than_the_free_area() {
    assert_eq!(fitted((1_600, 900), Some((1_366, 728))), (1_366, 728));
    assert_eq!(fitted((1_000, 900), Some((1_366, 728))), (1_000, 728));
    assert_eq!(fitted((1_000, 700), Some((1_366, 728))), (1_000, 700));
    for unknown in [None, Some((0, 728)), Some((1_366, -1))] {
        assert_eq!(fitted((1_600, 900), unknown), (1_600, 900));
    }
}
