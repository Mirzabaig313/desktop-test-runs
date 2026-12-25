//! The gallery's root: the shell inside the safe area, on the theme background.

use framebind_core::testing;
use framebind_core::testing::AppCounts;
use framebind_core::{Edges, Scene};
use framebind_widgets::default_theme;

use super::{FRAME_NS, H, SAFE, SCALE, lowest_glyph, phone, visible};

/// The top edge of the highest glyph drawn, in px.
fn highest_glyph(scene: &Scene) -> f32 {
    testing::instances(scene)
        .glyphs
        .iter()
        .filter_map(|g| visible(g.bounds, g.clip))
        .map(|b| b[1])
        .fold(f32::INFINITY, f32::min)
}

#[test]
fn the_shell_pads_by_the_safe_area_and_paints_the_background() {
    for dark in [false, true] {
        let mut p = phone();
        p.app.set_system_dark(dark);
        let frame = p.app.frame(0).expect("first frame");
        assert_eq!(
            frame.clear,
            default_theme(dark).colors.background,
            "the theme's background, dark {dark}"
        );
        let (top, bottom) = (highest_glyph(&frame.scene), lowest_glyph(&frame.scene));
        assert!(top >= SAFE.top * SCALE, "below the status bar: {top} px");
        assert!(
            bottom <= H as f32 - SAFE.bottom * SCALE,
            "above the gesture handle: {bottom} px"
        );
    }
}

#[test]
fn new_bars_move_the_shell_without_a_rebuild() {
    let mut p = phone();
    let first = p.app.frame(0).expect("first frame");
    let top = highest_glyph(&first.scene);
    p.app.recycle_scene(first.scene);
    let (elements, nodes) = (
        AppCounts::of(&p.app).live_elements,
        AppCounts::of(&p.app).live_reactive_nodes,
    );
    // The status bar grows by 20 dp: everything below it moves down by 20 dp.
    p.app.set_safe_area(Edges {
        top: SAFE.top + 20.0,
        ..SAFE
    });
    let moved = p.app.frame(FRAME_NS).expect("the new bars relay out");
    let moved_top = highest_glyph(&moved.scene);
    assert!(
        (moved_top - top - 20.0 * SCALE).abs() < 1.0,
        "moved: {top} px to {moved_top} px"
    );
    assert_eq!(
        AppCounts::of(&p.app).live_elements,
        elements,
        "no element made: nothing rebuilt"
    );
    assert_eq!(
        AppCounts::of(&p.app).live_reactive_nodes,
        nodes,
        "no reactive node made"
    );
}
