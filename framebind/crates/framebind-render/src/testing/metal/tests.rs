//! The public Metal handle: it returns the frame it drew, and a skipped frame, a ring overflow
//! and an unusable surface are errors. A device test starts with `Renderer::new`, so a machine
//! without a device fails it unless `FRAMEBIND_METAL_TESTS=skip` asks to skip.

use std::mem::size_of;

use super::Renderer;
use crate::backend::RenderError;
use crate::backend::WARN_RING_OVERFLOW;
use crate::color::Rgba;
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::geometry::Size;
use crate::instances::QuadInstance;
use crate::metal::NO_UNREAD_FRAME;
use crate::metal::tests::slots::{stall_slot, unstall_slot};
use crate::metal::tests::{CLEAR, quad, surface, with_short_waits};
use crate::scene::Scene;
use crate::testing::reference::{ReferenceAtlases, fnv1a_64, render};

#[test]
fn draw_returns_the_frame_it_drew() {
    let Some(mut renderer) = Renderer::new(surface(32)).expect("a Metal renderer") else {
        return;
    };
    let mut scene = Scene::default();
    scene.push_quad(quad(8.0, 8.0, 16.0, 16.0, Rgba(200, 40, 40, 255)));
    let image = renderer
        .draw(&scene, Vec::new(), CLEAR)
        .expect("the frame draws");
    let reference = render(&scene, CLEAR, surface(32), &ReferenceAtlases::new()).image;
    assert_eq!((image.width, image.height), (32, 32));
    assert!(image.pixels == reference.pixels, "the first frame");

    let empty = Scene::default();
    let black = Rgba(0, 0, 0, 255);
    let image = renderer
        .draw(&empty, Vec::new(), black)
        .expect("the next frame draws");
    let reference = render(&empty, black, surface(32), &ReferenceAtlases::new()).image;
    assert!(image.pixels == reference.pixels, "the new frame");
}

#[test]
fn a_fallback_surface_draws_its_quad() {
    use crate::metal::tests::assert_within_metal_bound;
    use crate::test_support::glass_page;
    // A surface that may only draw its fallback is its fallback quad in its place, and the
    // reference's within the Metal bound. The surfaces drawn as glass are in `glass_pass.rs`.
    let Some(mut renderer) = Renderer::new(surface(96)).expect("a Metal renderer") else {
        return;
    };
    let mut drawn = |scene: &Scene| {
        renderer
            .draw(scene, Vec::new(), CLEAR)
            .expect("the frame draws")
    };
    let mut scene = glass_page(true);
    for surface in &mut scene.glass {
        surface.item.fallback_only = true;
    }
    let image = drawn(&scene);
    let twin = drawn(&glass_page(false));
    assert_eq!(fnv1a_64(&image.pixels), fnv1a_64(&twin.pixels));
    assert_within_metal_bound("glass", &scene, Vec::new(), CLEAR, surface(96));
}

#[test]
fn a_fifth_glass_layer_is_no_error() {
    use crate::metal::tests::MAX_METAL_CHANNEL_DELTA;
    use crate::test_support::{glass_at, rect};
    use crate::testing::reference::{compare_rgba, render_glass};
    let Some(mut renderer) = Renderer::new(surface(96)).expect("a Metal renderer") else {
        return;
    };
    let mut scene = Scene::default();
    for i in 0..5 {
        // A label on each, which the next one's blur reads: so each is a layer of its own.
        let y = 4.0 + 16.0 * i as f32;
        scene.push_glass(glass_at(rect(4.0, y, 80.0, 14.0)));
        scene.push_quad(quad(8.0, y, 30.0, 12.0, Rgba(200, 40, 40, 255)));
    }
    let image = renderer.draw(&scene, Vec::new(), CLEAR);
    let image = image.expect("the fifth draws its fallback");
    let reference = render_glass(&scene, CLEAR, surface(96), &ReferenceAtlases::new());
    let difference = compare_rgba(&reference.pixels, &image.pixels, image.width);
    let largest = difference.max_channel_delta;
    assert!(largest <= MAX_METAL_CHANNEL_DELTA, "{largest}");
    let report = renderer.frame_report(&scene);
    assert_eq!(report.cost.glass.surfaces, 4);
}

#[test]
fn a_skipped_frame_is_an_error() {
    let Some(mut renderer) = Renderer::new(surface(8)).expect("a Metal renderer") else {
        return;
    };
    let scene = Scene::default();
    renderer
        .draw(&scene, Vec::new(), CLEAR)
        .expect("the first frame draws");
    stall_slot(&mut renderer.inner, 1);
    let skipped = with_short_waits(|| renderer.draw(&scene, Vec::new(), CLEAR));
    assert!(matches!(
        skipped,
        Err(RenderError::Unsupported(NO_UNREAD_FRAME))
    ));
    unstall_slot(&mut renderer.inner, 1);
    let image = renderer
        .draw(&scene, Vec::new(), CLEAR)
        .expect("the next frame draws");
    assert!(image.pixel(4, 4) == [30, 60, 90, 255], "the clear");
}

#[test]
fn a_ring_overflow_is_an_error() {
    let Some(mut renderer) = Renderer::new(surface(16)).expect("a Metal renderer") else {
        return;
    };
    let frame_bytes = RING_BYTES / u64::from(FRAMES_IN_FLIGHT);
    let count = frame_bytes / size_of::<QuadInstance>() as u64 + 1;
    let mut scene = Scene::default();
    for _ in 0..count {
        scene.push_quad(quad(0.0, 0.0, 16.0, 16.0, Rgba(255, 0, 0, 255)));
    }
    let overflowed = renderer.draw(&scene, Vec::new(), CLEAR);
    assert!(matches!(
        overflowed,
        Err(RenderError::Unsupported(WARN_RING_OVERFLOW))
    ));
    renderer
        .draw(&Scene::default(), Vec::new(), CLEAR)
        .expect("the next frame draws");
}

#[test]
fn an_unusable_surface_is_refused() {
    for size in [
        Size { w: 0, h: 64 },
        Size { w: 64, h: 0 },
        Size { w: 16_385, h: 1 },
    ] {
        assert!(matches!(
            Renderer::new(size),
            Err(RenderError::Device(i32::MIN))
        ));
    }
}
