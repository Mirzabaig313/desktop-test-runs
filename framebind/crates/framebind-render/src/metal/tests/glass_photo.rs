//! Glass and photos on Metal, and glass at a purge: a surface over a picture is solid and says nothing of
//! what the picture hides, and a purge that could not clear the pass's targets says so and frees none.

use super::super::backend::MetalBackend;
use super::super::flow::{BufferState, NOT_PERMITTED};
use super::glass_pass::{assert_zeroed, blurred, holds_pixels, renderer, textures};
use super::layer::backend_over;
use super::{draw_image, metal_excess, surface, with_short_waits, with_told_state};
use crate::backend::{Backend, FramePacket, Purge, RenderError};
use crate::geometry::{Rect, Size};
use crate::glass_scenes::{BLUE, PAGE, PHOTO, Page, RED, SIDE, glass_over, photo_upload};
use crate::purge::PurgeOps;
use crate::renderer_config::RendererConfig;
use crate::test_support::{glass_at, rect};
use crate::testing::reference::{ReferenceAtlases, render_glass};

const WHOLE: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 400.0,
    h: 400.0,
};

#[test]
fn glass_over_a_photo_shows_nothing_the_photo_hides() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&[photo_upload()]);
    let mut draw = |what: &str, scene, uploads| {
        let image = draw_image(&mut renderer, &scene, uploads, PAGE);
        let reference = render_glass(&scene, PAGE, surface(SIDE), &atlases);
        let (above, largest) = metal_excess(&reference, &image);
        assert_eq!(above, 0, "{what}: the largest difference is {largest}");
        image
    };
    let blue = draw("no photo", glass_over(BLUE, None), vec![photo_upload()]);
    let solid = glass_at(WHOLE).fallback;
    let solid = [solid.0, solid.1, solid.2, solid.3];
    assert_ne!(blue.pixel(200, 200), solid, "it is glass");
    // The photo comes, and what it covers changes: the surface is its fallback and says nothing of it.
    for under in [BLUE, RED] {
        let shown = draw("a photo", glass_over(under, Some(WHOLE)), Vec::new());
        assert_eq!(shown.pixel(200, 200), solid);
        assert_eq!(shown.pixel(10, 10), PHOTO);
    }
    // It moves out of the reach, and back, and goes.
    let away = rect(0.0, 0.0, 400.0, 30.0);
    let glass = draw("moved away", glass_over(BLUE, Some(away)), Vec::new());
    assert_eq!(glass.pixel(200, 200), blue.pixel(200, 200));
    let back = draw("moved back", glass_over(BLUE, Some(WHOLE)), Vec::new());
    assert_eq!(back.pixel(200, 200), solid);
    let gone = draw("gone", glass_over(BLUE, None), Vec::new());
    assert_eq!(gone.pixels, blue.pixels);
}

#[test]
fn a_photo_under_glass_lets_the_targets_go() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let glass = glass_over(BLUE, None);
    draw_image(&mut renderer, &glass, vec![photo_upload()], PAGE);
    let shown = textures(&renderer);
    assert!(holds_pixels(&mut renderer, &shown[0]));
    let photo = glass_over(BLUE, Some(WHOLE));
    draw_image(&mut renderer, &photo, Vec::new(), PAGE);
    assert_zeroed(&mut renderer, &shown);
    assert!(!blurred(&renderer) && !renderer.core.glass.has_targets());
}

/// A backend that drew glass and has no area, so that a purge draws nothing.
fn backend_with_glass() -> Option<MetalBackend> {
    let size = surface(SIDE);
    let (_layer, mut backend) = backend_over(size, size, &RendererConfig::new())?;
    let packet = FramePacket {
        scene: Page::new().scene(),
        uploads: Vec::new(),
        clear: PAGE,
    };
    backend.draw(packet).expect("the frame draws");
    backend.resize(Size { w: 0, h: 0 }).expect("resized");
    backend.core().wait_all_slots().expect("the frame ends");
    // The frame's own buffers are seen done already: what fails is the purge's clear.
    backend.core().slots = Default::default();
    Some(backend)
}

/// `step` on a backend that holds glass targets, with each clear it commits read as ending in `state`: it
/// returns an error and frees no target, and a purge after it, whose clear ends well, zeroes them all.
fn told_and_kept(state: BufferState, step: fn(&mut MetalBackend) -> Result<(), RenderError>) {
    let Some(mut backend) = backend_with_glass() else {
        return;
    };
    let shown = backend.glass_textures();
    let mut reader = renderer().expect("a reader");
    assert!(holds_pixels(&mut reader, &shown[0]));
    let result = with_short_waits(|| with_told_state(state, || step(&mut backend)));
    assert!(result.is_err(), "{state:?}");
    assert_eq!(backend.core().released.pending().len(), shown.len());
    backend.purge(Purge::default()).expect("purged");
    assert_eq!(backend.core().released.all().count(), 0);
    assert_zeroed(&mut reader, &shown);
}

#[test]
fn a_purge_tells_of_glass_it_could_not_clear() {
    for state in [BufferState::Failed(NOT_PERMITTED), BufferState::Pending] {
        told_and_kept(state, |backend| backend.purge(Purge::default()));
    }
}

/// The step that lets go of the targets a purge's own present drew.
#[test]
fn the_glass_step_of_a_purge_tells_its_error() {
    for state in [BufferState::Failed(NOT_PERMITTED), BufferState::Pending] {
        // SAFETY: `backend_with_glass` waited for every slot, so the GPU uses no target.
        told_and_kept(state, |backend| unsafe { backend.free_glass_images() });
    }
}
