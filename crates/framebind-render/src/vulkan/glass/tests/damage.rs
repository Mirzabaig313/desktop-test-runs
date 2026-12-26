//! Partial redraw on a device: a frame loads what its image holds and draws the changed region alone.

use super::*;
use crate::color::Rgba;
use crate::glass_scenes::{BLUE, Page, SIDE, TOOLBAR_AND_SIDEBAR, cut_scene};
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::{Glass, Scene};
use crate::vulkan::headless::Headless;

fn partial_gpu(side: u32) -> Option<Headless> {
    let config = RendererConfig::new()
        .with_lab_override(true)
        .with_stage(RendererStage::PartialRedraw, StageChoice::On);
    let gpu = Headless::new(square(side), &config)?;
    assert!(gpu.backend().partial.is_some());
    Some(gpu)
}

/// The pixels the last frame redrew.
fn redrawn(gpu: &Headless) -> u64 {
    let partial = gpu.backend().partial.as_ref();
    partial.expect("partial redraw is on").redrawn_pixels()
}

/// Draws `scene` twice: the second frame changes nothing.
fn settle(gpu: &mut Headless, scene: &dyn Fn() -> Scene) {
    for _ in 0..2 {
        draw_checked(gpu, "settling", scene());
    }
    assert_eq!((redrawn(gpu), blurred(gpu)), (0, false), "nothing changed");
}

/// Draws one frame into the image that the frames after it do not get.
fn draw_on_other(gpu: &mut Headless, what: &str, scene: Scene) {
    let held = gpu.hold_image();
    draw_checked(gpu, what, scene);
    gpu.give_back(held);
}

#[test]
fn partial_frames_match_the_reference() {
    let Some(mut gpu) = partial_gpu(SIDE) else {
        return;
    };
    let whole = u64::from(SIDE * SIDE);
    let mut page = Page::new();
    settle(&mut gpu, &|| page.scene());
    // Far from both bars: the square alone, and no backdrop.
    page.far = BLUE;
    draw_checked(&mut gpu, "far", page.scene());
    assert_eq!((redrawn(&gpu), blurred(&gpu)), (100, false));
    settle(&mut gpu, &|| page.scene());
    // Under the upper bar: it and the bar, once for each image, though one frame blurred alone.
    draw_on_other(&mut gpu, "another image", page.scene());
    page.card = BLUE;
    let bar = 300 * 44;
    draw_checked(&mut gpu, "a card under a bar", page.scene());
    assert!(blurred(&gpu));
    assert!(redrawn(&gpu) >= bar && redrawn(&gpu) < whole / 2);
    draw_on_other(&mut gpu, "the bar on another image", page.scene());
    assert!(!blurred(&gpu), "from the backdrop kept");
    assert!(redrawn(&gpu) >= bar && redrawn(&gpu) < whole / 2);
    settle(&mut gpu, &|| page.scene());
    // The tone of a bar alone: its pixels, from the backdrop kept.
    page.lower = page.lower.map(|g| Glass {
        tone: [0.3, 0.6, 0.1, 0.8],
        ..g
    });
    draw_checked(&mut gpu, "another tone", page.scene());
    assert!(!blurred(&gpu) && redrawn(&gpu) >= 250 * 40 && redrawn(&gpu) < whole / 2);
    settle(&mut gpu, &|| page.scene());
    // A bar that moves, then stands over a secret, and comes back.
    for (what, y, secret) in [
        ("moved", 330.0, false),
        ("a secret", 330.0, true),
        ("back", 330.0, false),
    ] {
        page.lower = page.lower.map(|mut g| {
            g.bounds.y = y;
            g.fallback_only = secret;
            g
        });
        draw_checked(&mut gpu, what, page.scene());
        assert!(redrawn(&gpu) < whole / 2, "{what}");
    }
    settle(&mut gpu, &|| page.scene());
}

#[test]
fn a_change_under_a_sheet_is_drawn_whole() {
    // The mark is a few pixels, but the glass over it is most of the surface.
    let side = crate::glass_scenes::CUT_SIDE;
    let Some(mut gpu) = partial_gpu(side) else {
        return;
    };
    let sheet = [crate::test_support::rect(20.0, 20.0, 1160.0, 1100.0)];
    settle(&mut gpu, &|| cut_scene(&sheet));
    let marked = |fill| {
        let mark =
            crate::glass_scenes::plain(crate::test_support::rect(600.0, 600.0, 4.0, 4.0), fill);
        let mut scene = Scene::default();
        scene.push_quad(mark);
        scene.push_glass(crate::test_support::glass_at(sheet[0]));
        scene
    };
    settle(&mut gpu, &|| marked(Rgba(0, 0, 0, 255)));
    draw_checked(&mut gpu, "a mark under a sheet", marked(BLUE));
    assert_eq!(redrawn(&gpu), u64::from(side * side));
    // The toolbar and the sidebar meet no mark of the window's other half.
    settle(&mut gpu, &|| cut_scene(&TOOLBAR_AND_SIDEBAR));
}
