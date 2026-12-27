//! Pictures behind glass: what the glass shows of them, when a kept backdrop is drawn again for one, and what
//! no image of the pass may hold of what they hide.

use super::*;
use crate::alloc_count::heap_ops;
use crate::backend::TextureUpload;
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::glass_photos::{
    HIDDEN_PAGE, HiddenBoxes, Refills, Step, cut_photo_scene, grid_scenes, leaks, marked,
    one_bar_over_a_photo, photo_scenes, photo_uploads, slot_life, step_counts,
};
use crate::glass_scenes::{
    BLUE, CUT_SIDE, FULL_SHEET, PAGE, PHOTO, RED, SIDE, TOOLBAR_AND_SIDEBAR, atlas_uploads,
    glass_over, photo_upload,
};
use crate::identity::compare_rgba;
use crate::picture_plan::WARN_PICTURE_CREATE_FAILED;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::test_support::rect;
use crate::testing::reference::{ReferenceAtlases, render_glass};
use crate::vulkan::headless::Headless;

const WHOLE: Rect = rect(0.0, 0.0, 400.0, 400.0);

/// A config whose lab has `stage` on.
fn staged(stage: RendererStage) -> RendererConfig {
    RendererConfig::new()
        .with_lab_override(true)
        .with_stage(stage, StageChoice::On)
}

/// A backend for each way a frame with pictures is drawn: as an app makes it, with depth, and with partial
/// redraw. One after another: a test that held some while it waits for the next could wait for ever, as the
/// harness gives out a few at a time.
fn each_way(size: Size) -> impl Iterator<Item = (&'static str, Headless)> {
    ["as it is", "depth", "partial"]
        .into_iter()
        .filter_map(move |name| {
            let plain = RendererConfig::new();
            let gpu = match name {
                "depth" => Headless::with_depth(size, &plain),
                "partial" => Headless::new(size, &staged(RendererStage::PartialRedraw)),
                _ => Headless::new(size, &plain),
            };
            Some((name, gpu?))
        })
}

/// How many surfaces of the last frame are glass.
fn live(gpu: &Headless) -> usize {
    let plan = gpu.backend().glass.plan().expect("a plan");
    let glass = 0..gpu.scene().glass.len();
    glass.filter(|&g| !plan.draws_fallback(g)).count()
}

#[test]
fn glass_over_a_photo_shows_the_photo() {
    for (name, mut gpu) in each_way(square(SIDE)) {
        let green = Rgba(PHOTO[0], PHOTO[1], PHOTO[2], 255);
        let quad = gpu.draw(glass_over(green, None), vec![photo_upload()], PAGE);
        for under in [BLUE, RED] {
            let shown = gpu.draw(glass_over(under, Some(WHOLE)), Vec::new(), PAGE);
            let what = format!("{name}, over {under:?}");
            assert_eq!(shown.pixel(200, 200), quad.pixel(200, 200), "{what}");
            assert_eq!(leaks(&shown.pixel(200, 200)), 0, "{what}");
        }
    }
}

#[test]
fn photos_under_glass_match_the_reference() {
    for (name, mut gpu) in each_way(square(SIDE)) {
        let uploads = || -> Vec<TextureUpload> {
            atlas_uploads().into_iter().chain(photo_uploads()).collect()
        };
        let mut atlases = ReferenceAtlases::new();
        atlases.apply(&uploads());
        for (i, (scene_name, scene)) in photo_scenes().into_iter().enumerate() {
            let what = format!("{name}, {scene_name}");
            let uploads = if i == 0 { uploads() } else { Vec::new() };
            draw_uploading(&mut gpu, &what, scene, uploads, &atlases);
            assert!(blurred(&gpu), "{what}");
            assert_eq!(live(&gpu), gpu.scene().glass.len(), "{what}");
        }
    }
}

/// The slots' textures decode their texels themselves: the backdrop is drawn in the form the screen is.
#[test]
fn photos_of_the_other_form_match_the_screen() {
    let config = staged(RendererStage::PictureSrgbTexture);
    let Some(mut gpu) = Headless::new(square(SIDE), &config) else {
        return;
    };
    let green = Rgba(PHOTO[0], PHOTO[1], PHOTO[2], 255);
    let quad = gpu.draw(glass_over(green, None), vec![photo_upload()], PAGE);
    let shown = gpu.draw(glass_over(BLUE, Some(WHOLE)), Vec::new(), PAGE);
    assert_eq!(shown.pixels, quad.pixels);
}

#[test]
fn a_photo_across_strips_matches() {
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&photo_uploads());
    for (what, glasses) in [
        ("a toolbar and a sidebar", &TOOLBAR_AND_SIDEBAR[..]),
        ("a full sheet", &FULL_SHEET[..]),
    ] {
        let Some(mut gpu) = gpu(CUT_SIDE) else {
            return;
        };
        let scene = cut_photo_scene(glasses);
        draw_uploading(&mut gpu, what, scene, photo_uploads(), &atlases);
    }
}

#[test]
fn a_backdrop_follows_its_slot() {
    // Partial redraw is told of a new picture by the scene's generation, which says nothing here.
    for depth in [false, true] {
        let config = RendererConfig::new();
        let made = match depth {
            true => Headless::with_depth(square(SIDE), &config),
            false => Headless::new(square(SIDE), &config),
        };
        let Some(mut gpu) = made else {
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
            atlases.apply(&uploads);
            draw_uploading(&mut gpu, what, scene, uploads, &atlases);
            assert_eq!(blurred(&gpu), blurs, "{what}");
        }
    }
}

/// A create the device refuses: the screen draws nothing for the picture, and neither does the glass. The
/// next create into the slot is another picture, though the scene says the same of it.
#[test]
fn a_refused_photo_is_not_under_the_glass() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let scene = || glass_over(BLUE, Some(WHOLE));
    let bare = gpu.draw(glass_over(BLUE, None), Vec::new(), PAGE);
    let mut sets = Vec::new();
    gpu.backend_mut().pictures.swap_free_sets(&mut sets);
    let refused = gpu.draw(scene(), vec![photo_upload()], PAGE);
    assert_eq!(refused.pixels, bare.pixels);
    let warned = gpu.backend_mut().flush_warnings();
    assert!(warned.iter().any(|w| w.kind == WARN_PICTURE_CREATE_FAILED));
    gpu.backend_mut().pictures.swap_free_sets(&mut sets);
    let kept = gpu.draw(scene(), Vec::new(), PAGE);
    assert_eq!(kept.pixels, bare.pixels);
    let shown = gpu.draw(scene(), vec![photo_upload()], PAGE);
    assert!(blurred(&gpu));
    assert_eq!(leaks(&shown.pixel(200, 200)), 0, "the green photo");
}

/// Each frame frees most of the photos the frame before it blurs, with nothing waited for between them, and
/// one in five is read; more are freed than the deferred list holds. It does not show a texture freed under a
/// frame in flight: neither the pixels nor the validation layer told in a run with that fault. The tests of the
/// picture slots do (`a_release_clears_then_frees_after_the_fence`).
#[test]
fn photos_go_while_frames_blur_them() {
    let size = square(220);
    for (seed, (name, mut gpu)) in (0u64..).zip(each_way(size)) {
        let mut atlases = ReferenceAtlases::new();
        let mut frames = Refills::new(seed, size);
        for frame in 0..25 {
            let uploads = frames.uploads();
            atlases.apply(&uploads);
            gpu.submit(frames.scene(), uploads, PAGE).expect("a frame");
            assert!(blurred(&gpu), "{name}, frame {frame}");
            if frame % 5 == 4 {
                let shown = gpu.image();
                let reference = render_glass(gpu.scene(), PAGE, size, &atlases);
                assert_close(&format!("{name}, frame {frame}"), &reference, &shown);
            }
        }
    }
}

/// The picture's own mark and the paint walk's, each without the other: the same solid surface, and no image
/// in use left of the glass that showed the photo before.
#[test]
fn either_mark_turns_glass_over_a_photo_solid() {
    for (name, mut gpu) in each_way(square(SIDE)) {
        let scene = |picture, walk| marked(glass_over(BLUE, Some(WHOLE)), picture, walk);
        let mut uploads = vec![photo_upload()];
        let mut solid = None;
        for (picture, walk) in [(true, false), (false, true), (true, true)] {
            let what = format!("{name}, picture {picture}, walk {walk}");
            let shown = gpu.draw(scene(false, false), std::mem::take(&mut uploads), PAGE);
            assert!(blurred(&gpu), "{what}: the photo is blurred again");
            let held = images(&gpu);
            let marked = gpu.draw(scene(picture, walk), Vec::new(), PAGE);
            assert!(shown.pixels != marked.pixels, "{what}: solid");
            assert_eq!(images(&gpu).len(), 0, "{what}: let go");
            assert_gone_zeroed(&mut gpu, &held);
            let solid = solid.get_or_insert_with(|| marked.pixels.clone());
            assert!(*solid == marked.pixels, "{what}: one fill");
        }
    }
}

#[test]
fn a_secret_photo_turns_its_own_bar_alone() {
    for (name, mut gpu) in each_way(square(SIDE)) {
        let mut atlases = ReferenceAtlases::new();
        atlases.apply(&photo_uploads());
        let mut uploads = photo_uploads();
        for at in 0..2 {
            for secret in [false, true, false] {
                let [upper, lower] = one_bar_over_a_photo();
                let (scene, over) = if at == 0 { upper } else { lower };
                let scene = marked(scene, secret, false);
                let what = format!("{name}, bar {over}, secret {secret}");
                let uploads = std::mem::take(&mut uploads);
                draw_uploading(&mut gpu, &what, scene, uploads, &atlases);
                let plan = gpu.backend().glass.plan().expect("a plan");
                assert_eq!(plan.draws_fallback(over), secret, "{what}");
                assert!(!plan.draws_fallback(1 - over), "{what}: the other bar");
            }
        }
    }
}

/// Photos hide boxes no one marked: no image of the pass and no pixel of the frame has their colour, and glass
/// over a photo has the photo's own.
#[test]
fn glass_shows_photos_and_nothing_they_hide() {
    let (mut shown, mut boxes, mut read, mut surfaces, mut partial) = (0, 0, 0, 0, 0);
    let sizes = [
        Size { w: 320, h: 240 },
        Size { w: 131, h: 97 },
        Size { w: 90, h: 300 },
    ];
    for (seed, size) in (0u64..).zip(sizes) {
        for (name, mut gpu) in each_way(size) {
            let mut atlases = ReferenceAtlases::new();
            let mut frames = HiddenBoxes::new(seed, size);
            // Most frames change too much for a part to be redrawn.
            let frames_of_it = if name == "partial" { 100 } else { 40 };
            for frame in 0..frames_of_it {
                let next = frames.next();
                atlases.apply(&next.uploads);
                let image = gpu.draw(next.scene, next.uploads, HIDDEN_PAGE);
                let what = format!("{name}, {size:?}, frame {frame}");
                assert_eq!(leaks(&image.pixels), 0, "{what}: on the screen");
                for of in images(&gpu) {
                    let bytes = gpu.read(of);
                    assert_eq!(leaks(&bytes), 0, "{what}: in an image");
                    read += 1;
                }
                let reference = render_glass(gpu.scene(), HIDDEN_PAGE, size, &atlases);
                let difference = compare_rgba(&reference.pixels, &image.pixels, size.w);
                let largest = difference.max_channel_delta;
                assert!(largest <= MAX_VULKAN_CHANNEL_DELTA, "{what}: {largest}");
                let plan = gpu.backend().glass.plan().expect("a plan");
                let last = gpu.scene().glass.len() - 1;
                let known = next.shown.filter(|_| !plan.draws_fallback(last));
                if let Some(([x, y], green)) = known {
                    let pixel = image.pixel(x, y);
                    assert!(pixel[1].abs_diff(green) <= 2, "{what}: {pixel:?}, {green}");
                    shown += 1;
                }
                if let Some(redrawn) = gpu.backend().partial.as_ref() {
                    let pixels = u64::from(size.w) * u64::from(size.h);
                    partial += usize::from(redrawn.redrawn_pixels() < pixels);
                }
                surfaces += live(&gpu);
                boxes += next.boxes;
            }
        }
    }
    println!(
        "vulkan hidden boxes | {boxes} boxes, {surfaces} surfaces, {shown} shown, {read} read, \
         {partial} partial frames"
    );
    assert!(boxes > 300 && surfaces > 300 && shown > 50 && read > 1000 && partial > 10);
}

#[test]
fn a_steady_frame_of_photos_under_glass_allocates_nothing() {
    let size = Size { w: 600, h: 400 };
    // The heap operations of each frame of a scrolling grid, with the pass on and off.
    let count = |on: bool| {
        let mut gpu = Headless::new(size, &RendererConfig::new())?;
        if !on {
            gpu.backend_mut().glass.end();
        }
        let mut uploads = grid_scenes(size, true).uploads;
        for scene in grid_scenes(size, true).scenes {
            gpu.draw(scene, std::mem::take(&mut uploads), PAGE);
        }
        assert_eq!(blurred(&gpu), on);
        let frames = grid_scenes(size, true).scenes.into_iter().map(|scene| {
            heap_ops(|| {
                gpu.submit(scene, Vec::new(), PAGE).expect("a frame");
            })
        });
        Some(frames.collect::<Vec<u64>>())
    };
    // What is left in both is the driver's.
    assert_eq!(count(true), count(false), "as with the pass off");
}

/// What a bar over a photo grid that scrolls costs on this device, beside the same bar over plain boxes.
#[test]
#[ignore = "a measurement, run by hand"]
fn photo_grid_gpu_time() {
    let phone = Size { w: 1206, h: 2622 };
    for (name, photos) in [("photos", true), ("plain boxes", false)] {
        let Some(mut gpu) = Headless::new(phone, &RendererConfig::new()) else {
            return;
        };
        gpu.backend_mut().glass.set_unlimited();
        let mut times = Vec::new();
        let mut counts = String::new();
        for round in 0..6 {
            let grid = grid_scenes(phone, photos);
            let mut uploads = if round == 0 { grid.uploads } else { Vec::new() };
            for scene in grid.scenes {
                gpu.submit(scene, std::mem::take(&mut uploads), PAGE)
                    .expect("a frame");
                assert!(blurred(&gpu), "every frame draws the backdrop");
                times.extend(gpu.backend().glass.last_gpu_ns());
                counts = step_counts(gpu.backend().glass.plan().expect("a plan"));
            }
        }
        times.sort_unstable();
        let (least, median) = (times[0] / 1_000, times[times.len() / 2] / 1_000);
        println!("photo grid gpu | {name} | least/median us: {least}/{median} | {counts}");
    }
}
