//! Pictures behind glass on Metal: what the glass shows of them, when a kept backdrop is drawn again for
//! one, and what no texture of the pass may hold of what they hide; and glass at a purge, which tells of
//! the targets it could not clear and frees none of them.

use super::super::Renderer;
use super::super::backend::MetalBackend;
use super::super::flow::{BufferState, NOT_PERMITTED};
use super::glass_pass::{assert_zeroed, blurred, holds_pixels, renderer, textures};
use super::layer::backend_over;
use super::{draw_image, level_counts, metal_or_skip, surface, with_short_waits, with_told_state};
use crate::alloc_count::heap_ops;
use crate::backend::{Backend, FramePacket, Purge, RenderError, TextureUpload};
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::glass_photos::{
    HIDDEN_PAGE, HiddenBoxes, Refills, Step, cut_photo_scene, grid_scenes, leaks, marked,
    one_bar_over_a_photo, photo_scenes, photo_uploads, slot_life,
};
use crate::glass_scenes::{
    BLUE, CUT_SIDE, FULL_SHEET, PAGE, PHOTO, Page, RED, SIDE, TOOLBAR_AND_SIDEBAR, atlas_uploads,
    glass_over, photo_upload,
};
use crate::picture_plan::WARN_PICTURE_CREATE_FAILED;
use crate::purge::PurgeOps;
use crate::renderer_config::RendererConfig;
use crate::scene::Scene;
use crate::testing::reference::{Image, ReferenceAtlases, render_glass};

const WHOLE: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 400.0,
    h: 400.0,
};

/// Draws `scene` over `clear` on `renderer`, a surface of `size`, and holds the frame to the reference with
/// `atlases`, which has the uploads of every frame so far and takes `uploads`.
fn draw_with(
    (renderer, atlases): (&mut Renderer, &mut ReferenceAtlases),
    what: &str,
    (scene, uploads): (&Scene, Vec<TextureUpload>),
    (clear, size): (Rgba, Size),
) -> Image {
    atlases.apply(&uploads);
    let image = draw_image(renderer, scene, uploads, clear);
    let reference = render_glass(scene, clear, size, atlases);
    let counts = level_counts(&reference.pixels, &image.pixels);
    println!(
        "metal glass photos | {what} | d1={} d2={} above={} largest={}",
        counts.at_least_1, counts.at_least_2, counts.above_bound, counts.largest
    );
    assert_eq!(counts.above_bound, 0, "{what}: {}", counts.largest);
    image
}

#[test]
fn glass_over_a_photo_shows_the_photo() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let green = Rgba(PHOTO[0], PHOTO[1], PHOTO[2], 255);
    let quad = glass_over(green, None);
    let quad = draw_image(&mut renderer, &quad, vec![photo_upload()], PAGE);
    for under in [BLUE, RED] {
        let shown = glass_over(under, Some(WHOLE));
        let shown = draw_image(&mut renderer, &shown, Vec::new(), PAGE);
        assert_eq!(shown.pixel(200, 200), quad.pixel(200, 200), "{under:?}");
        assert_eq!(leaks(&shown.pixel(200, 200)), 0);
    }
}

#[test]
fn photos_under_glass_match_the_reference() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut atlases = ReferenceAtlases::new();
    let mut uploads: Vec<TextureUpload> =
        atlas_uploads().into_iter().chain(photo_uploads()).collect();
    for (what, scene) in photo_scenes() {
        let frame = (&scene, std::mem::take(&mut uploads));
        let on = (PAGE, surface(SIDE));
        draw_with((&mut renderer, &mut atlases), what, frame, on);
        assert!(blurred(&renderer));
        let plan = renderer.core.glass.plan().expect("a plan");
        let glass = 0..scene.glass.len();
        assert!(glass.into_iter().all(|g| !plan.draws_fallback(g)), "{what}");
    }
}

#[test]
fn a_photo_across_strips_matches() {
    let size = surface(CUT_SIDE);
    for (what, glasses) in [
        ("a toolbar and a sidebar", &TOOLBAR_AND_SIDEBAR[..]),
        ("a full sheet", &FULL_SHEET[..]),
    ] {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(size)) else {
            return;
        };
        let scene = cut_photo_scene(glasses);
        let frame = (&scene, photo_uploads());
        let atlases = &mut ReferenceAtlases::new();
        draw_with((&mut renderer, atlases), what, frame, (PAGE, size));
    }
}

#[test]
fn a_backdrop_follows_its_slot() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut atlases = ReferenceAtlases::new();
    for step in slot_life() {
        let Step {
            what,
            scene,
            uploads,
            blurs,
        } = step;
        let on = (PAGE, surface(SIDE));
        draw_with((&mut renderer, &mut atlases), what, (&scene, uploads), on);
        assert_eq!(blurred(&renderer), blurs, "{what}");
    }
}

/// A create Metal refuses: the screen draws nothing for the picture, and neither does the glass. The next
/// create into the slot is another picture, though the scene says the same of it.
#[test]
fn a_refused_photo_is_not_under_the_glass() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = glass_over(BLUE, Some(WHOLE));
    let bare = glass_over(BLUE, None);
    let bare = draw_image(&mut renderer, &bare, Vec::new(), PAGE);
    renderer.core.pictures.refuse_creates = true;
    let refused = draw_image(&mut renderer, &scene, vec![photo_upload()], PAGE);
    assert_eq!(refused.pixels, bare.pixels);
    let warned = renderer.take_warnings();
    assert!(warned.iter().any(|w| w.kind == WARN_PICTURE_CREATE_FAILED));
    let kept = draw_image(&mut renderer, &scene, Vec::new(), PAGE);
    assert_eq!(kept.pixels, bare.pixels);
    renderer.core.pictures.refuse_creates = false;
    let shown = draw_image(&mut renderer, &scene, vec![photo_upload()], PAGE);
    assert!(blurred(&renderer));
    assert_eq!(leaks(&shown.pixel(200, 200)), 0, "the green photo");
}

/// Each frame frees most of the photos the frame before it blurs, with nothing waited for between them, and
/// one in five is read.
#[test]
fn photos_go_while_frames_blur_them() {
    let size = surface(220);
    for seed in 0..4 {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(size)) else {
            return;
        };
        let mut atlases = ReferenceAtlases::new();
        let mut frames = Refills::new(seed, size);
        for frame in 0..40 {
            let uploads = frames.uploads();
            atlases.apply(&uploads);
            let scene = frames.scene();
            renderer.draw(&scene, uploads, PAGE).expect("the frame");
            assert!(blurred(&renderer));
            if frame % 5 == 4 {
                let shown = renderer.read_image().expect("it reads");
                let reference = render_glass(&scene, PAGE, size, &atlases);
                let counts = level_counts(&reference.pixels, &shown.pixels);
                let (above, largest) = (counts.above_bound, counts.largest);
                assert_eq!(above, 0, "seed {seed}, frame {frame}: {largest}");
            }
        }
    }
}

/// The picture's own mark and the paint walk's, each without the other: the same solid surface, and no
/// texture left of the glass that showed the photo before.
#[test]
fn either_mark_turns_glass_over_a_photo_solid() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = |picture, walk| marked(glass_over(BLUE, Some(WHOLE)), picture, walk);
    let mut uploads = vec![photo_upload()];
    let mut solid = None;
    for (picture, walk) in [(true, false), (false, true), (true, true)] {
        let what = format!("picture {picture}, walk {walk}");
        let glass = scene(false, false);
        let shown = draw_image(&mut renderer, &glass, std::mem::take(&mut uploads), PAGE);
        assert!(blurred(&renderer), "{what}: the photo is blurred again");
        let marked = draw_image(&mut renderer, &scene(picture, walk), Vec::new(), PAGE);
        assert!(shown.pixels != marked.pixels, "{what}: solid");
        assert_eq!(textures(&renderer).len(), 0, "{what}: let go");
        let solid = solid.get_or_insert_with(|| marked.pixels.clone());
        assert!(*solid == marked.pixels, "{what}: one fill");
    }
}

#[test]
fn a_secret_photo_turns_its_own_bar_alone() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let atlases = &mut ReferenceAtlases::new();
    let mut uploads = photo_uploads();
    let on = (PAGE, surface(SIDE));
    for (mut scene, over) in one_bar_over_a_photo() {
        for secret in [false, true, false] {
            scene = marked(scene, secret, false);
            let frame = (&scene, std::mem::take(&mut uploads));
            let what = format!("bar {over}, secret {secret}");
            draw_with((&mut renderer, atlases), &what, frame, on);
            let plan = renderer.core.glass.plan().expect("a plan");
            assert_eq!(plan.draws_fallback(over), secret, "{what}");
            assert!(!plan.draws_fallback(1 - over), "{what}: the other bar");
        }
    }
}

/// Photos hide boxes no one marked: no texture of the pass and no pixel of the frame has their colour, and
/// glass over a photo has the photo's own.
#[test]
fn glass_shows_photos_and_nothing_they_hide() {
    let (mut shown, mut boxes, mut read, mut live) = (0, 0, 0, 0);
    for (seed, size) in (0u64..).zip([
        Size { w: 200, h: 160 },
        Size { w: 131, h: 97 },
        Size { w: 90, h: 300 },
    ]) {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(size)) else {
            return;
        };
        let mut atlases = ReferenceAtlases::new();
        let mut frames = HiddenBoxes::new(seed, size);
        for frame in 0..100 {
            let next = frames.next();
            atlases.apply(&next.uploads);
            let image = draw_image(&mut renderer, &next.scene, next.uploads, HIDDEN_PAGE);
            let what = format!("{size:?}, frame {frame}");
            assert_eq!(leaks(&image.pixels), 0, "{what}: on the screen");
            for texture in textures(&renderer) {
                let bytes = renderer.read_texture(&texture).expect("it reads");
                assert_eq!(leaks(&bytes), 0, "{what}: in a texture");
                read += 1;
            }
            let reference = render_glass(&next.scene, HIDDEN_PAGE, size, &atlases);
            let counts = level_counts(&reference.pixels, &image.pixels);
            assert_eq!(counts.above_bound, 0, "{what}: {}", counts.largest);
            let plan = renderer.core.glass.plan().expect("a plan");
            let last = next.scene.glass.len() - 1;
            if let Some(([x, y], green)) = next.shown.filter(|_| !plan.draws_fallback(last)) {
                let pixel = image.pixel(x, y);
                assert!(pixel[1].abs_diff(green) <= 2, "{what}: {pixel:?}, {green}");
                shown += 1;
            }
            live += (0..=last).filter(|&g| !plan.draws_fallback(g)).count();
            boxes += next.boxes;
        }
    }
    println!("metal hidden boxes | {boxes} boxes, {live} surfaces, {shown} shown, {read} read");
    assert!(boxes > 300 && live > 300 && shown > 50 && read > 1000);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "objc2's debug-build message checks allocate on Metal calls with a struct argument; run with --release"
)]
fn a_steady_frame_of_photos_under_glass_allocates_nothing() {
    let size = Size { w: 1206, h: 600 };
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(size)) else {
        return;
    };
    let grid = grid_scenes(size, true);
    let mut uploads = grid.uploads;
    for scene in grid.scenes.iter().chain(&grid.scenes) {
        renderer
            .draw(scene, std::mem::take(&mut uploads), PAGE)
            .expect("warm-up");
    }
    let ops = heap_ops(|| {
        for scene in &grid.scenes {
            renderer.draw(scene, Vec::new(), PAGE).expect("a frame");
        }
    });
    assert!(blurred(&renderer));
    assert_eq!(ops, 0);
}

/// What a bar over a photo grid that scrolls costs on this GPU, beside the same bar over plain boxes.
#[test]
#[ignore = "a measurement, run by hand"]
fn photo_grid_gpu_time() {
    let phone = Size { w: 1206, h: 2622 };
    let mut arms = Vec::new();
    for (name, photos) in [("photos", true), ("plain boxes", false)] {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(phone)) else {
            return;
        };
        renderer.core.set_report(true);
        let grid = grid_scenes(phone, photos);
        renderer
            .draw(&grid.scenes[9], grid.uploads, PAGE)
            .expect("the first frame");
        arms.push((name, renderer, grid.scenes, Vec::new()));
    }
    for _ in 0..24 {
        for (_, renderer, scenes, times) in &mut arms {
            for (frame, scene) in scenes.iter().enumerate() {
                renderer.draw(scene, Vec::new(), PAGE).expect("the frame");
                renderer.read_image().expect("it ended");
                assert!(blurred(renderer), "every frame draws the backdrop");
                renderer.core.timing.finish_kept_buffer();
                let report = renderer.frame_report(Some(scene)).expect("asked for");
                // The first frames of a round bring the clock back up.
                if frame >= scenes.len() / 2 {
                    times.extend(report.glass_gpu_ns);
                }
            }
        }
    }
    for (name, renderer, _, mut times) in arms {
        times.sort_unstable();
        let us = |at: usize| times.get(at).map_or(0, |ns| ns / 1_000);
        let bytes: usize = textures(&renderer)
            .iter()
            .map(|texture| objc2_metal::MTLResource::allocatedSize(&**texture))
            .sum();
        let middle = times.len() / 2;
        println!(
            "photo grid gpu | {name} | least/median us: {}/{} of {} | targets {bytes} B | {}",
            us(0),
            us(middle),
            times.len(),
            crate::glass_photos::step_counts(renderer.core.glass.plan().expect("a plan"))
        );
    }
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
