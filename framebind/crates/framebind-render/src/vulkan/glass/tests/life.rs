//! When the images of the pass are made and when they go: zeroed before their first read and before their
//! memory is freed, and freed only after the frames in flight.

use std::time::Duration;

use super::*;
use crate::backend::{Backend, Purge};
use crate::draw_plan::glass::{GLASS_TARGET_IDLE_NS, WARN_GLASS_PASS_FAILED};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::glass::session::{
    GLASS_BUDGET_FRAMES, GLASS_BUDGET_NS, ToldTimes, WARN_GLASS_BUDGET, WARN_GLASS_GPU,
};
use crate::glass_scenes::{
    BLUE, PAGE, Page, RED, SIDE, column_scene, light_page, plain, wide_page,
};
use crate::renderer_config::{IdentityCheck, RendererConfig, RetentionCheck};
use crate::scene::{Glass, Scene};
use crate::test_support::{glass_at, rect};
use crate::testing::reference::{ReferenceAtlases, render};
use crate::vulkan::headless::{self, Headless};

/// Past [`GLASS_TARGET_IDLE_NS`].
const IDLE: Duration = Duration::from_nanos(GLASS_TARGET_IDLE_NS as u64 + 1);

/// The images of one layer with a light blur and of the page.
const LAYER_AND_PAGE: usize = 4;

/// Where they are among [`images`].
const HALF: usize = 0;
const LIGHT: usize = 2;
const PAGE_IMAGE: usize = 3;

fn age(gpu: &mut Headless, by: Duration) {
    gpu.backend_mut().glass.age(by);
}

/// [`light_page`] with its upper bar alone, over a secret or not.
fn one_bar(secret: bool) -> Page {
    let mut page = light_page();
    page.lower = None;
    page.upper.fallback_only = secret;
    page
}

#[test]
fn a_new_image_shows_nothing_of_its_memory() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "the first frame", one_bar(false).scene());
    let made = images(&gpu);
    assert_eq!(made.len(), LAYER_AND_PAGE);
    for (i, image) in made.into_iter().enumerate() {
        let bytes = gpu.read(image);
        // The harness fills new memory with one byte, which no texel of these scenes is made of.
        let old = bytes.chunks(4).filter(|t| *t == [headless::OLD; 4]).count();
        assert_eq!(old, 0, "image {i} of {} texels", bytes.len() / 4);
    }
}

#[test]
fn a_page_is_made_with_its_formats_listed() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    for lists in [true, false] {
        // Lavapipe takes the list; a device that does not gets none.
        assert!(gpu.backend().gpu.format_lists || !lists);
        gpu.backend_mut().gpu.format_lists = lists;
        gpu.backend_mut().purge(PURGE).expect("the purge");
        draw_checked(&mut gpu, "a new page", one_bar(false).scene());
        assert_eq!(headless::page_lists(), Some(lists));
    }
}

#[test]
fn a_fallback_for_a_secret_zeroes_every_image() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "a light blur", one_bar(false).scene());
    let shown = images(&gpu);
    for (i, what) in [
        (HALF, "the backdrop"),
        (LIGHT, "the light blur"),
        (PAGE_IMAGE, "the page"),
    ] {
        assert!(holds_pixels(&mut gpu, shown[i]), "{what} is there");
    }
    draw_checked(&mut gpu, "over a secret", one_bar(true).scene());
    assert_gone_zeroed(&mut gpu, &shown);
    assert!(images(&gpu).is_empty());
}

#[test]
fn a_surface_beside_a_secret_starts_anew() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let mut page = Page::new();
    draw_checked(&mut gpu, "glass", page.scene());
    let shown = images(&gpu);
    page.upper.fallback_only = true;
    draw_checked(&mut gpu, "the upper bar over a secret", page.scene());
    assert_gone_zeroed(&mut gpu, &shown);
    // The lower bar is glass, from a target of its own, which the next frame uses again.
    assert!(blurred(&gpu));
    draw_checked(&mut gpu, "the same again", page.scene());
    assert!(!blurred(&gpu), "a secret that stays blurs nothing again");
}

#[test]
fn images_are_freed_after_the_frames_in_flight() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let alive = LAYER_AND_PAGE as i64;
    draw_checked(&mut gpu, "a light blur", one_bar(false).scene());
    assert_eq!(headless::images(), alive);
    // The frame of slot 1 lets them go; slot 0's fence comes next and says nothing about it.
    for (frame, (waiting, left)) in [([0, 4], alive), ([0, 4], alive), ([0, 0], 0)]
        .into_iter()
        .enumerate()
    {
        gpu.draw(one_bar(true).scene(), Vec::new(), PAGE);
        assert_eq!(
            gpu.backend().glass.kept().waiting(),
            waiting,
            "frame {frame}"
        );
        assert_eq!(headless::images(), left, "frame {frame}");
    }
}

#[test]
fn a_light_blur_is_made_where_read() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "no light blur", wide_page().scene());
    assert_eq!(images(&gpu).len(), LAYER_AND_PAGE - 1);
    draw_checked(&mut gpu, "a light blur", light_page().scene());
    let shown = images(&gpu)[LIGHT];
    assert!(holds_pixels(&mut gpu, shown), "the light blur");
    // It goes on its own when no frame reads it for a while, though its layer is drawn each frame.
    draw_checked(&mut gpu, "none again", wide_page().scene());
    assert_eq!(images(&gpu)[LIGHT], shown, "kept for a while");
    let mut gone = false;
    for _ in 0..3 {
        age(&mut gpu, IDLE / 2);
        draw_checked(&mut gpu, "none for a while", wide_page().scene());
        if !gone && !images(&gpu).contains(&shown) {
            assert_gone_zeroed(&mut gpu, &[shown]);
            gone = true;
        }
    }
    assert!(gone);
    draw_checked(&mut gpu, "made again", light_page().scene());
}

#[test]
fn the_page_goes_while_backdrops_stay() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let page = || Page::new().scene();
    draw_checked(&mut gpu, "first", page());
    let made = images(&gpu);
    let drawn_on = *made.last().expect("the page");
    assert!(holds_pixels(&mut gpu, drawn_on));
    // Frames that keep every backdrop draw on no page: it goes, zeroed, and the layers stay.
    age(&mut gpu, IDLE / 2);
    draw_checked(&mut gpu, "kept", page());
    age(&mut gpu, IDLE - IDLE / 2);
    draw_checked(&mut gpu, "kept for longer", page());
    assert!(!blurred(&gpu));
    assert_gone_zeroed(&mut gpu, &[drawn_on]);
    assert_eq!(images(&gpu), made[..made.len() - 1]);
    let changed = Page {
        card: BLUE,
        ..Page::new()
    };
    draw_checked(&mut gpu, "a page once more", changed.scene());
    assert_eq!(images(&gpu).len(), made.len());
}

#[test]
fn a_larger_image_zeroes_the_old_one() {
    let Some(mut gpu) = gpu(1000) else {
        return;
    };
    draw_checked(&mut gpu, "a bar", column_scene(400.0, 40.0));
    let bar = images(&gpu);
    assert!(holds_pixels(&mut gpu, bar[HALF]), "the bar's blur");
    draw_checked(&mut gpu, "a sheet", column_scene(1000.0, 1000.0));
    assert_eq!(images(&gpu)[HALF].1.h, 512, "a sheet's target");
    assert_gone_zeroed(&mut gpu, &bar);
}

#[test]
fn a_sheets_target_shrinks_to_a_bars() {
    let Some(mut gpu) = gpu(1000) else {
        return;
    };
    let mut draw = |[w, h]: [f32; 2], by: Duration| {
        age(&mut gpu, by);
        let before = images(&gpu);
        draw_checked(&mut gpu, "a target in use", column_scene(w, h));
        let height = images(&gpu)[HALF].1.h;
        if height == 128 {
            assert_gone_zeroed(&mut gpu, &before[..2]);
        }
        height
    };
    let bar = [400.0, 40.0];
    assert_eq!(draw([1000.0, 1000.0], Duration::ZERO), 512, "a sheet");
    assert_eq!(
        draw(bar, Duration::ZERO),
        512,
        "a bar in the sheet's target"
    );
    assert_eq!(draw(bar, IDLE / 2), 512, "for a while");
    assert_eq!(
        draw(bar, IDLE / 2 + IDLE / 4),
        128,
        "then in one of its own"
    );
}

#[test]
fn targets_released_after_idle() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let mut solid = Page::new();
    solid.upper.fallback_only = true;
    solid.lower = None;
    // Surfaces that all draw their fallback use no target, as no glass does.
    let empty = Scene::default;
    let others: [&dyn Fn() -> Scene; 2] = [&empty, &|| solid.scene()];
    for other in others {
        draw_checked(&mut gpu, "glass", Page::new().scene());
        let shown = images(&gpu);
        gpu.draw(empty(), Vec::new(), PAGE);
        assert_eq!(images(&gpu), shown, "kept for a while");
        draw_checked(&mut gpu, "back in time", Page::new().scene());
        assert!(!blurred(&gpu), "with its blur");
        age(&mut gpu, IDLE);
        gpu.draw(other(), Vec::new(), PAGE);
        assert!(images(&gpu).is_empty(), "released");
        assert_gone_zeroed(&mut gpu, &shown);
    }
    draw_checked(&mut gpu, "much later", Page::new().scene());
    assert!(blurred(&gpu));
}

#[test]
fn a_target_in_use_is_not_released() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "first", Page::new().scene());
    for _ in 0..3 {
        age(&mut gpu, IDLE / 2);
        draw_checked(&mut gpu, "used", Page::new().scene());
        assert!(!blurred(&gpu), "kept, with its blur");
    }
}

/// Holds that the last frame drew every surface as its fallback and that the pass holds no image but those
/// that wait for a fence, zeroed.
fn assert_off(gpu: &mut Headless, scene: &dyn Fn() -> Scene, side: u32) {
    let image = gpu.draw(scene(), Vec::new(), PAGE);
    let atlases = ReferenceAtlases::new();
    let fallbacks = render(gpu.scene(), PAGE, square(side), &atlases).image;
    assert_close("every surface its fallback", &fallbacks, &image);
    assert!(!blurred(gpu) && images(gpu).is_empty());
    for image in going(gpu) {
        assert!(!holds_pixels(gpu, image));
    }
}

#[test]
fn a_failed_image_turns_the_pass_off() {
    // Each image the second scene makes fails in turn: the target's two, its light blur and the page.
    for made in 0..LAYER_AND_PAGE as u32 {
        let Some(mut gpu) = gpu(1000) else {
            return;
        };
        draw_checked(&mut gpu, "a bar", column_scene(400.0, 40.0));
        let bar = images(&gpu);
        gpu.backend_mut().take_warnings();
        gpu.backend().glass.images_left.set(Some(made));
        let sheet = || {
            let mut scene = Scene::default();
            scene.push_quad(plain(rect(0.0, 0.0, 90.0, 900.0), RED));
            scene.push_glass(Glass {
                blur_px: 5.0,
                ..glass_at(rect(0.0, 0.0, 1000.0, 1000.0))
            });
            scene
        };
        assert_off(&mut gpu, &sheet, 1000);
        let zeroed: Vec<_> = bar
            .iter()
            .filter(|image| going(&gpu).contains(image))
            .collect();
        assert_eq!(zeroed.len(), bar.len(), "image {made}: the bar's go");
        gpu.backend().glass.images_left.set(None);
        assert_off(&mut gpu, &sheet, 1000);
        assert_off(&mut gpu, &sheet, 1000);
        assert_eq!(headless::images(), 0, "image {made}: nothing is left");
        let warnings = gpu.backend_mut().flush_warnings();
        let noted = warnings.iter().find(|w| w.kind == WARN_GLASS_PASS_FAILED);
        assert_eq!(
            noted.map(|w| w.count),
            Some(1),
            "image {made}: {warnings:?}"
        );
    }
}

/// How often `kind` was noted since the last look.
fn noted(gpu: &mut Headless, kind: &str) -> u32 {
    let warnings = gpu.backend_mut().flush_warnings();
    let noted = warnings.iter().filter(|w| w.kind == kind);
    noted.map(|w| w.count).sum()
}

/// Holds the pass to the session's limits, on a device that has what the pass needs or not.
fn limit(gpu: &mut Headless, strong: bool) {
    let backend = gpu.backend_mut();
    backend.glass.limit(strong, &mut backend.warnings);
}

#[test]
fn a_spent_budget_zeroes_and_draws_fallbacks() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    limit(&mut gpu, true);
    gpu.backend_mut().glass.told = Some(ToldTimes::steady(GLASS_BUDGET_NS as u64 + 1));
    let page = |frame: u32| Page {
        card: [RED, BLUE][frame as usize % 2],
        ..Page::new()
    };
    // A slot's time is read when the slot is used again.
    let glass_frames = GLASS_BUDGET_FRAMES + FRAMES_IN_FLIGHT - 1;
    for frame in 0..glass_frames {
        draw_checked(&mut gpu, "within the thirty", page(frame).scene());
        assert!(!images(&gpu).is_empty(), "frame {frame}");
    }
    let shown = images(&gpu);
    // The frame that reads the thirtieth time is itself drawn with fallbacks.
    assert_off(&mut gpu, &|| page(glass_frames).scene(), SIDE);
    assert_gone_zeroed(&mut gpu, &shown);
    assert_eq!(noted(&mut gpu, WARN_GLASS_BUDGET), 1);
    // Nothing brings the glass back: not fast frames, and not another backend, which the app makes when its
    // window comes back.
    gpu.backend_mut().glass.told = Some(ToldTimes::steady(GLASS_BUDGET_NS as u64 / 2));
    for frame in 0..4 {
        assert_off(&mut gpu, &|| page(frame).scene(), SIDE);
    }
    drop(gpu);
    let mut next = page_gpu().expect("a device, as above");
    limit(&mut next, true);
    assert_off(&mut next, &|| page(0).scene(), SIDE);
    assert_eq!(noted(&mut next, WARN_GLASS_BUDGET), 0, "said once");
}

#[test]
fn only_frames_that_blur_count() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    limit(&mut gpu, true);
    gpu.backend_mut().glass.told = Some(ToldTimes::steady(GLASS_BUDGET_NS as u64 + 1));
    // One frame of these drew a backdrop, and every later one kept it.
    for _ in 0..2 * GLASS_BUDGET_FRAMES {
        gpu.draw(Page::new().scene(), Vec::new(), PAGE);
    }
    draw_checked(&mut gpu, "kept backdrops", Page::new().scene());
    assert_eq!(noted(&mut gpu, WARN_GLASS_BUDGET), 0);
}

#[test]
fn another_windows_end_reaches_the_pass() {
    let (Some(mut slow), Some(mut other)) = (page_gpu(), page_gpu()) else {
        return;
    };
    limit(&mut slow, true);
    limit(&mut other, true);
    let shown = {
        draw_checked(&mut other, "both windows", Page::new().scene());
        images(&other)
    };
    limit(&mut slow, false);
    assert_off(&mut other, &|| Page::new().scene(), SIDE);
    assert_gone_zeroed(&mut other, &shown);
    assert_eq!(
        noted(&mut other, WARN_GLASS_GPU),
        0,
        "the first one said it"
    );
}

#[test]
fn a_device_without_support_draws_fallbacks() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    limit(&mut gpu, false);
    assert_off(&mut gpu, &|| Page::new().scene(), SIDE);
    assert_eq!(headless::images(), 0, "nothing was made");
    assert_eq!(noted(&mut gpu, WARN_GLASS_GPU), 1);
}

#[test]
fn a_purge_zeroes_and_frees_every_image() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    // A bar goes over a secret, so some images are in use and some wait for their fence.
    draw_checked(&mut gpu, "glass", light_page().scene());
    let mut beside = light_page();
    beside.upper.fallback_only = true;
    draw_checked(&mut gpu, "beside a secret", beside.scene());
    let (used, waiting) = (images(&gpu).len(), going(&gpu).len());
    assert!(used > 0 && waiting > 0);
    headless::watch_releases();
    let purge = Purge {
        uploads: Vec::new(),
        presents: 0,
        keep_last: true,
        off_screen: false,
    };
    gpu.backend_mut().purge(purge).expect("the purge");
    assert_eq!(headless::releases(), [(used + waiting, 0)]);
    assert_eq!(headless::images(), 0);
    draw_checked(&mut gpu, "after it", light_page().scene());
    assert!(blurred(&gpu), "the keys went with the targets");
}

#[test]
fn the_drop_zeroes_and_frees_every_image() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "glass", light_page().scene());
    let used = images(&gpu).len();
    headless::watch_releases();
    gpu.end();
    assert_eq!(headless::releases(), [(used, 0)]);
    assert_eq!((headless::images(), headless::passes()), (0, 0));
}

/// Draws a page of glass, and waits until the device is done with it.
fn drawn_page(config: &RendererConfig) -> Option<Headless> {
    let mut gpu = Headless::new(square(SIDE), config)?;
    for _ in 0..2 {
        draw_checked(&mut gpu, "glass", light_page().scene());
    }
    Some(gpu)
}

const PURGE: Purge = Purge {
    uploads: Vec::new(),
    presents: 0,
    keep_last: true,
    off_screen: false,
};

#[test]
fn a_purge_whose_clear_fails_says_so() {
    let Some(mut gpu) = drawn_page(&RendererConfig::new()) else {
        return;
    };
    let used = images(&gpu).len();
    headless::fail_waits(true);
    let result = gpu.backend_mut().purge(PURGE);
    headless::fail_waits(false);
    assert!(result.is_err(), "the purge says {result:?}");
    assert_eq!(headless::images(), used as i64, "none is freed");
    assert_eq!(headless::begun_after_a_failure(), Some(0));
    // The host drops the backend after an error. One that draws on gets fallbacks, and no image is made.
    assert_off_with_images(&mut gpu, used);
    // The drop waits for the device first, so it may zero and free them.
    headless::watch_releases();
    gpu.end();
    assert_eq!(headless::releases(), [(used, 0)]);
    assert_eq!((headless::images(), headless::passes()), (0, 0));
}

/// Holds that a frame draws every surface as its fallback while `images` images stay.
fn assert_off_with_images(gpu: &mut Headless, images: usize) {
    // The clear that was not waited for is done.
    gpu.image();
    let image = gpu.draw(light_page().scene(), Vec::new(), PAGE);
    let fallbacks = render(gpu.scene(), PAGE, square(SIDE), &ReferenceAtlases::new()).image;
    assert_close("every surface its fallback", &fallbacks, &image);
    assert_eq!(headless::images(), images as i64);
}

#[test]
fn a_drop_whose_clear_fails_leaks() {
    let Some(mut gpu) = drawn_page(&RendererConfig::new()) else {
        return;
    };
    let used = images(&gpu).len() as i64;
    headless::fail_waits(true);
    gpu.end();
    headless::fail_waits(false);
    // The GPU may still work on what the clear was given: nothing is freed, and no buffer is reset.
    assert_eq!(headless::images(), used, "the images stay");
    assert_eq!(headless::begun_after_a_failure(), Some(0));
}

#[test]
fn a_pass_with_no_timer_draws_no_glass() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    headless::fail_timers(true);
    assert_off(&mut gpu, &|| Page::new().scene(), SIDE);
    headless::fail_timers(false);
    assert_off(&mut gpu, &|| Page::new().scene(), SIDE);
    assert_eq!((headless::images(), headless::passes()), (0, 0));
    assert_eq!(noted(&mut gpu, WARN_GLASS_PASS_FAILED), 1);
}

#[test]
fn a_backend_asks_its_device_at_the_start() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let ended = |gpu: &mut Headless| {
        let backend = gpu.backend_mut();
        // SAFETY: the backend's device is valid.
        unsafe { backend.glass.start(&backend.gpu, &mut backend.warnings) };
        noted(gpu, WARN_GLASS_GPU) == 1
    };
    assert!(!ended(&mut gpu), "a device that has all of it");
    let limits = gpu.backend().gpu.limits;
    gpu.backend_mut().gpu.limits.max_framebuffer_height = 2048;
    assert!(ended(&mut gpu), "one that draws on no page");
    assert_off(&mut gpu, &|| Page::new().scene(), SIDE);
    gpu.backend_mut().gpu.limits = limits;
}

#[test]
fn a_backend_asks_for_gpu_time_at_the_start() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    let backend = gpu.backend_mut();
    let bits = std::mem::replace(&mut backend.gpu.timestamp_valid_bits, 0);
    // SAFETY: the backend's device is valid.
    unsafe { backend.glass.start(&backend.gpu, &mut backend.warnings) };
    backend.gpu.timestamp_valid_bits = bits;
    assert_eq!(noted(&mut gpu, WARN_GLASS_GPU), 1);
    assert_off(&mut gpu, &|| Page::new().scene(), SIDE);
}

#[test]
fn a_frame_that_failed_trusts_no_target() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "first", Page::new().scene());
    draw_checked(&mut gpu, "kept", Page::new().scene());
    assert!(!blurred(&gpu));
    gpu.backend_mut().glass.frame_failed();
    draw_checked(
        &mut gpu,
        "after one that was not shown",
        Page::new().scene(),
    );
    assert!(blurred(&gpu));
}

#[test]
fn the_drop_zeroes_what_a_failed_frame_let_go() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "glass", one_bar(false).scene());
    let shown = images(&gpu);
    // Its commands, which zero what the bar over a secret showed, are never submitted.
    gpu.backend_mut().glass.fails_record = true;
    let failed = gpu.submit(one_bar(true).scene(), Vec::new(), PAGE);
    assert!(failed.is_err(), "the frame fails");
    assert_eq!(going(&gpu), shown);
    assert!(holds_pixels(&mut gpu, shown[HALF]), "nothing zeroed it");
    headless::watch_releases();
    gpu.end();
    assert_eq!(headless::releases(), [(shown.len(), 0)]);
    assert_eq!(headless::images(), 0);
}

#[test]
fn a_new_swapchain_blurs_again() {
    let Some(mut gpu) = page_gpu() else {
        return;
    };
    draw_checked(&mut gpu, "first", Page::new().scene());
    gpu.backend_mut().resize(square(SIDE)).expect("a swapchain");
    draw_checked(&mut gpu, "on another swapchain", Page::new().scene());
    assert!(blurred(&gpu));
}

#[test]
fn a_check_that_draws_ahead_holds_glass_back() {
    // Each draws the frame, or one of its own, before the frame's backdrops are drawn, so every surface under
    // it is its fallback.
    let lab = RendererConfig::new().with_lab_override(true);
    let checks = [
        (
            "readback",
            lab.with_identity_check(IdentityCheck::SelfCheck),
        ),
        ("opaque", lab.with_identity_check(IdentityCheck::Opaque)),
        ("replay", lab.with_replay_passes(2)),
    ];
    for (what, config) in checks {
        let Some(mut gpu) = Headless::new(square(SIDE), &config) else {
            return;
        };
        assert!(gpu.backend().lab_draws_ahead(), "{what}");
        assert_off(&mut gpu, &|| Page::new().scene(), SIDE);
    }
    let retention = lab.with_retention_check(RetentionCheck::Bytes);
    let Some(mut gpu) = Headless::new(square(SIDE), &retention) else {
        return;
    };
    assert!(!gpu.backend().lab_draws_ahead());
    assert!(gpu.backend().retention.is_some(), "retention");
    assert_off(&mut gpu, &|| Page::new().scene(), SIDE);
}
