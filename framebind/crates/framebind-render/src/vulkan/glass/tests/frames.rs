//! The frames of the pass against the CPU reference, and when a backdrop is drawn again and when not.

use std::mem::size_of;

use super::*;
use crate::alloc_count::heap_ops;
use crate::backend::TextureUpload;
use crate::color::Rgba;
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::glass_scenes::{
    BLUE, CUT_SIDE, FULL_SHEET, PAGE, PHOTO, Page, RED, SIDE, TOOLBAR_AND_SIDEBAR, atlas_uploads,
    column_scene, crossing_reach, cut_scene, every_kind_under_glass, glass_over, light_page,
    photo_upload, plain, two_places, upper_bars,
};
use crate::identity::compare_rgba;
use crate::instances::QuadInstance;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::{Glass, Scene};
use crate::test_support::{glass_at, glass_page, rect};
use crate::testing::reference::{ReferenceAtlases, render_glass};
use crate::vulkan::headless::Headless;

#[test]
fn glass_frames_match_the_reference() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "two bars", Page::new().scene());
    for (name, page) in upper_bars() {
        draw_checked(&mut gpu, name, page.scene());
    }
}

#[test]
fn glass_over_a_photo_shows_nothing_the_photo_hides() {
    let partial = RendererConfig::new()
        .with_lab_override(true)
        .with_stage(RendererStage::PartialRedraw, StageChoice::On);
    let whole = rect(0.0, 0.0, 400.0, 400.0);
    for config in [RendererConfig::new(), partial] {
        let Some(mut gpu) = Headless::new(square(SIDE), &config) else {
            return;
        };
        let mut atlases = ReferenceAtlases::new();
        atlases.apply(&[photo_upload()]);
        let mut draw = |what: &str, scene: Scene, uploads: Vec<TextureUpload>| {
            draw_uploading(&mut gpu, what, scene, uploads, &atlases)
        };
        let blue = draw("no photo", glass_over(BLUE, None), vec![photo_upload()]);
        let solid = glass_at(whole).fallback;
        let solid = [solid.0, solid.1, solid.2, solid.3];
        assert_ne!(blue.pixel(200, 200), solid, "it is glass");
        // The photo comes, and what it covers changes: the surface is its fallback and says nothing of it.
        for under in [BLUE, RED] {
            let shown = draw("a photo", glass_over(under, Some(whole)), Vec::new());
            assert_eq!(shown.pixel(200, 200), solid);
            assert_eq!(shown.pixel(10, 10), PHOTO);
        }
        // It moves out of the reach, and back, and goes.
        let away = rect(0.0, 0.0, 400.0, 30.0);
        let glass = draw("moved away", glass_over(BLUE, Some(away)), Vec::new());
        assert_eq!(glass.pixel(200, 200), blue.pixel(200, 200));
        let back = draw("moved back", glass_over(BLUE, Some(whole)), Vec::new());
        assert_eq!(back.pixel(200, 200), solid);
        let gone = draw("gone", glass_over(BLUE, None), Vec::new());
        assert_eq!(gone.pixels, blue.pixels);
    }
}

#[test]
fn a_photo_under_glass_lets_the_images_go() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let whole = Some(rect(0.0, 0.0, 400.0, 400.0));
    gpu.draw(glass_over(BLUE, None), vec![photo_upload()], PAGE);
    let shown = images(&gpu);
    assert!(holds_pixels(&mut gpu, shown[0]));
    gpu.draw(glass_over(BLUE, whole), Vec::new(), PAGE);
    assert_gone_zeroed(&mut gpu, &shown);
    assert!(images(&gpu).is_empty());
}

#[test]
fn surfaces_of_two_blurs_share_a_target() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    // One surface that reads the backdrop as it is, one light blur and one wide one.
    let page = Page {
        upper: Glass {
            blur_px: 0.0,
            sharp_px: 0.0,
            ..Page::new().upper
        },
        ..Page::new()
    };
    let mut scene = page.scene();
    scene.push_glass(Glass {
        blur_px: 6.0,
        sharp_px: 1.0,
        ..glass_at(rect(40.0, 150.0, 120.0, 40.0))
    });
    draw_checked(&mut gpu, "three blurs", scene);
    let plan = gpu.backend().glass.plan().expect("a plan");
    let rungs: Vec<u8> = plan.surfaces().iter().map(|s| s.rungs).collect();
    assert_eq!((plan.layers().len(), rungs), (1, vec![0b1, 0b11011, 0b111]));
}

#[test]
fn every_rung_matches_the_reference() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    // Both reads on each rung and between each two, straight and bent by the lens.
    for (i, blur_px) in [
        2.0, 4.0, 5.228, 8.0, 10.599, 16.0, 21.268, 30.0, 42.572, 60.0, 85.161, 102.0,
    ]
    .into_iter()
    .enumerate()
    {
        let mut page = Page::new();
        page.upper.blur_px = blur_px;
        page.upper.sharp_px = blur_px * 0.7;
        page.upper.lens.blur_share = [0.0, 0.5, 1.0][i % 3];
        draw_checked(&mut gpu, &format!("a blur of {blur_px}"), page.scene());
    }
}

#[test]
fn light_blurs_match_the_reference() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let mut page = light_page();
    draw_checked(&mut gpu, "light blurs", page.scene());
    let plan = gpu.backend().glass.plan().expect("planned");
    assert!(plan.layers()[0].has_light_blur());
    // The lower bar's reads both leave rung 1 for the backdrop as it is.
    page.lower = page.lower.map(|g| Glass {
        blur_px: 1.0,
        sharp_px: 1.0,
        ..g
    });
    draw_checked(&mut gpu, "one light blur", page.scene());
}

#[test]
fn each_backdrop_stays_in_its_place() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "a wide card under the lower bar", two_places());
    let plan = gpu.backend().glass.plan().expect("a plan");
    assert_eq!((plan.layers().len(), plan.surfaces().len()), (1, 2));
}

#[test]
fn every_kind_lies_under_glass() {
    let Some(mut gpu) = gpu(64) else {
        return;
    };
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&atlas_uploads());
    let scene = every_kind_under_glass();
    let image = draw_uploading(&mut gpu, "every kind", scene, atlas_uploads(), &atlases);
    // The backdrop read the atlases of its own frame: without them the glyphs are missing.
    let bare = render_glass(gpu.scene(), PAGE, square(64), &ReferenceAtlases::new());
    let without = compare_rgba(&bare.pixels, &image.pixels, 64).max_channel_delta;
    assert!(without > MAX_VULKAN_CHANNEL_DELTA, "{without}");
}

#[test]
fn surfaces_over_and_under_others_match() {
    let Some(mut gpu) = gpu(96) else {
        return;
    };
    // Four surfaces, one only a fallback, some under others, one under a clip and a darken.
    draw_checked(&mut gpu, "surfaces over others", glass_page(true));
}

#[test]
fn a_page_cut_into_strips_matches() {
    let Some(mut gpu) = gpu(CUT_SIDE) else {
        return;
    };
    for (what, glasses, page) in [
        (
            "a toolbar and a sidebar",
            &TOOLBAR_AND_SIDEBAR[..],
            (1280, 384),
        ),
        ("a sheet", &FULL_SHEET[..], (1280, 640)),
    ] {
        draw_checked(&mut gpu, what, cut_scene(glasses));
        let (_, size, _) = *images(&gpu).last().expect("the page");
        assert_eq!((size.w, size.h), page, "{what}");
    }
}

#[test]
fn a_small_surface_on_a_larger_page_matches() {
    // The pass over the page takes the bar's tiles alone, on a page made for a sheet that still holds the
    // sheet's backdrop past them.
    let Some(mut gpu) = gpu(1000) else {
        return;
    };
    let mut page = None;
    for (what, w, h) in [("a sheet", 1000.0, 1000.0), ("a bar", 400.0, 40.0)] {
        draw_checked(&mut gpu, what, column_scene(w, h));
        assert!(blurred(&gpu), "{what}");
        let drawn_on = *images(&gpu).last().expect("the page");
        assert_eq!(*page.get_or_insert(drawn_on), drawn_on, "{what}: the same");
    }
}

#[test]
fn a_reach_keeps_out_what_lies_past_it() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let [dark, light] = [Rgba(0, 0, 0, 255), Rgba(255, 255, 255, 255)].map(|outside| {
        let scene = crossing_reach(outside);
        let image = draw_checked(&mut gpu, "content that crosses the reach", scene);
        (150..191u32)
            .flat_map(|y| (150..191u32).map(move |x| (x, y)))
            .map(|(x, y)| image.pixel(x, y))
            .collect::<Vec<_>>()
    });
    assert!(dark == light, "the glass shows what lies past its reach");
}

#[test]
fn unchanged_backdrop_records_no_pass() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let mut page = Page::new();
    let mut step = |page: &Page, what: &str| {
        draw_checked(&mut gpu, what, page.scene());
        blurred(&gpu)
    };
    assert!(step(&page, "first"), "the first frame");
    assert!(!step(&page, "again"), "the same frame");
    page.far = BLUE;
    assert!(!step(&page, "far"), "a change outside both reaches");
    page.label = BLUE;
    assert!(!step(&page, "label"), "a change on the glass");
    page.upper.tone = [0.3, 0.6, 0.1, 0.8];
    assert!(!step(&page, "tone"), "another tone over the same backdrop");
    page.card = BLUE;
    assert!(step(&page, "card"), "a change under a bar");
    assert!(!step(&page, "card again"), "and the same again");
}

#[test]
fn an_atlas_upload_blurs_again() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let atlases = ReferenceAtlases::new();
    for (uploads, expected) in [
        (Vec::new(), true),
        (atlas_uploads(), true),
        (Vec::new(), false),
    ] {
        let scene = Page::new().scene();
        draw_uploading(&mut gpu, "after an upload", scene, uploads, &atlases);
        assert_eq!(blurred(&gpu), expected);
    }
}

#[test]
fn a_frame_that_dropped_instances_keeps_no_blur() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let frame_bytes = RING_BYTES / u64::from(FRAMES_IN_FLIGHT);
    for _ in 0..2 {
        let mut crowded = Scene::default();
        for _ in 0..frame_bytes / size_of::<QuadInstance>() as u64 + 1 {
            crowded.push_quad(plain(rect(385.0, 200.0, 5.0, 5.0), BLUE));
        }
        crowded.push_quad(plain(rect(40.0, 30.0, 120.0, 60.0), RED));
        crowded.push_glass(Page::new().upper);
        gpu.draw(crowded, Vec::new(), PAGE);
        assert!(blurred(&gpu), "a frame after one that dropped some");
    }
}

#[test]
fn nothing_drawn_after_reaches_the_backdrop() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "before", Page::new().scene());
    let first = images(&gpu)[0];
    let before = gpu.read(first);
    // A field drawn on the bar, after it: over it and inside its reach.
    let covered = || {
        let mut scene = Page::new().scene();
        scene.push_quad(plain(rect(0.0, 0.0, 400.0, 80.0), Rgba(255, 0, 255, 255)));
        scene
    };
    draw_checked(&mut gpu, "covered", covered());
    assert!(!blurred(&gpu), "the backdrop is the same");
    gpu.backend_mut().glass.retire_all();
    draw_checked(&mut gpu, "covered, from nothing", covered());
    assert!(blurred(&gpu), "drawn again");
    let again = images(&gpu)[0];
    let after = gpu.read(again);
    assert!(before == after, "the backdrop holds nothing of it");
}

#[test]
fn glass_reports_its_gpu_time_and_reuse() {
    let config = RendererConfig::new().with_frame_report(true);
    let Some(mut gpu) = Headless::new(square(crate::glass_scenes::SIDE), &config) else {
        return;
    };
    let mut page = Page::new();
    let mut draw = |page: &Page| {
        draw_checked(&mut gpu, "a reported frame", page.scene());
        gpu.backend().frame_report().expect("asked for")
    };
    let first = draw(&page);
    assert_eq!((first.glass_gpu_ns, first.cost.glass.reused), (None, 0));
    assert_eq!(first.cost.glass.surfaces, 2);
    let second = draw(&page);
    assert_eq!((second.glass_gpu_ns, second.cost.glass.reused), (None, 2));
    // The first frame's slot is waited for again.
    let ns = draw(&page).glass_gpu_ns.expect("the blurred frame's time");
    assert!(ns > 0 && ns < 10_000_000_000, "{ns}");
    // A frame that keeps its backdrops leaves the number, and a later one that draws them renews it.
    assert_eq!(draw(&page).glass_gpu_ns, Some(ns));
    page.card = BLUE;
    draw(&page);
    draw(&page);
    assert_ne!(draw(&page).glass_gpu_ns, Some(ns));
}

#[test]
fn a_time_is_given_once() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    gpu.draw(Page::new().scene(), Vec::new(), PAGE);
    let backend = gpu.backend_mut();
    // SAFETY: `draw` left the device idle, so the slot's submission has finished.
    let mut read = || unsafe { backend.glass.read_time(&backend.gpu.device, 0) };
    assert!(read().is_some_and(|time| time.gpu_ns > 0));
    assert_eq!(read(), None);
}

#[test]
fn a_steady_frame_allocates_nothing_with_glass() {
    let (Some(mut on), Some(mut off)) = (page_gpu(), page_gpu()) else {
        return;
    };
    off.backend_mut().glass.end();
    // The bars read a light blur too; the frames take turns at the card's colour, then keep it.
    let pages = [RED, BLUE].map(|card| Page {
        card,
        ..light_page()
    });
    for frame in 0..6 {
        for gpu in [&mut on, &mut off] {
            gpu.draw(pages[frame % 2].scene(), Vec::new(), PAGE);
        }
    }
    let count = |gpu: &mut Headless| {
        [0, 1, 1, 1].map(|card: usize| {
            let scene = pages[card].scene();
            heap_ops(|| {
                gpu.submit(scene, Vec::new(), PAGE).expect("a frame");
            })
        })
    };
    // Two frames that blur, then two that keep. What is left in both is the driver's.
    let with_glass = count(&mut on);
    assert!(!blurred(&on) && !images(&on).is_empty());
    assert_eq!(with_glass, count(&mut off), "as with the pass off");
}
