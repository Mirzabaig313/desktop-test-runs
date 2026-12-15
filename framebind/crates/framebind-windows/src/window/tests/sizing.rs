//! The size and scale a client is told.

use framebind_host::host::viewport::{MAX_SURFACE_SIDE_PX, Viewport};

use super::super::sizing::{Sizing, default_client_px};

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
fn the_default_size_follows_the_scale() {
    assert_eq!(default_client_px(96), (1_024, 720));
    assert_eq!(default_client_px(144), (1_536, 1_080));
    assert_eq!(default_client_px(0), (1_024, 720));
}
