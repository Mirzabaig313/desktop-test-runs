//! The session's limits on the glass pass (`glass/session/mod.rs`) on Metal: a weak GPU, a pass over its
//! budget, what the switch leaves behind, and where the times come from.

use std::time::{Duration, Instant};

use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLCommandQueue, MTLDevice, MTLGPUFamily};

use super::super::Renderer;
use super::super::device::{Gpu, apple_family};
use super::super::output::{Acquired, Output};
use super::super::report::Timing;
use super::glass_pass::{
    BLUE, PAGE, Page, SIDE, assert_zeroed, blurred, draw_checked, holds_pixels, renderer, textures,
    timed_scene,
};
use super::{atlas_uploads, draw_image, level_counts, metal_or_skip, surface, with_gpu};
use crate::alloc_count::heap_ops;
use crate::backend::{RenderError, WARN_ACQUIRE_TIMEOUT};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::{Rect, Size};
use crate::glass::GlassTime;
use crate::glass::session::{
    GLASS_BUDGET_FRAMES, GLASS_BUDGET_NS, MetalFamilies, ToldTimes, WARN_GLASS_BUDGET,
    WARN_GLASS_GPU,
};
use crate::scene::{Glass, GlassLens, GlassRim, Scene};
use crate::testing::reference::{ReferenceAtlases, render};

/// An A13, the floor.
const FLOOR: MetalFamilies = MetalFamilies {
    apple: 6,
    mac2: false,
};
/// An A12.
const WEAK: MetalFamilies = MetalFamilies {
    apple: 5,
    mac2: false,
};
/// A time within the budget.
const BUDGET_KEPT: u64 = GLASS_BUDGET_NS as u64;
const OVER: u64 = GLASS_BUDGET_NS as u64 + 1;

/// Two pages whose backdrops differ, so that drawing them in turn blurs in every frame.
fn pages() -> [Scene; 2] {
    let mut blue = Page::new();
    blue.card = BLUE;
    [Page::new().scene(), blue.scene()]
}

fn limit(renderer: &mut Renderer, families: MetalFamilies) {
    let core = &mut renderer.core;
    core.glass.limit(families, &mut core.warnings);
}

/// Draws `scene` and checks that every surface is the opaque fallback, with no target kept.
fn draw_fallbacks(renderer: &mut Renderer, what: &str, scene: &Scene) {
    let image = draw_image(renderer, scene, Vec::new(), PAGE);
    let fallbacks = render(scene, PAGE, surface(SIDE), &ReferenceAtlases::new()).image;
    let counts = level_counts(&fallbacks.pixels, &image.pixels);
    assert_eq!(counts.above_bound, 0, "{what}: every surface its fallback");
    assert!(!blurred(renderer), "{what}: nothing is blurred");
    assert!(!renderer.core.glass.has_targets(), "{what}: no target");
}

fn warned(renderer: &mut Renderer) -> Vec<(&'static str, u32)> {
    let warnings = renderer.core.warnings.flush();
    warnings.iter().map(|w| (w.kind, w.count)).collect()
}

/// The frames whose time is known once `drawn` frames are: a slot's buffer is read when the slot is
/// used again.
fn read_after(drawn: u32) -> u32 {
    drawn.saturating_sub(FRAMES_IN_FLIGHT)
}

/// Draws the frames after which the next one reads the thirtieth time over the budget; that frame's number.
fn draw_up_to_the_switch(renderer: &mut Renderer, pages: &[Scene; 2]) -> u32 {
    renderer.core.timing.told_glass = Some(ToldTimes::steady(OVER));
    let glass_frames = GLASS_BUDGET_FRAMES + FRAMES_IN_FLIGHT - 1;
    for frame in 0..glass_frames {
        draw_checked(renderer, "within the thirty", &pages[frame as usize % 2]);
        assert!(blurred(renderer), "frame {frame}");
    }
    assert_eq!(read_after(glass_frames), GLASS_BUDGET_FRAMES - 1);
    glass_frames
}

/// An output with no texture for the frame, as a layer with no drawable free is.
struct Late(Size);

impl Output for Late {
    fn begin(&mut self, _gpu: &Gpu) -> Result<Option<Acquired>, RenderError> {
        Ok(None)
    }

    fn finish(
        &mut self,
        _buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        Ok(())
    }

    fn size(&self) -> Size {
        self.0
    }
}

#[test]
fn weak_gpu_draws_every_glass_as_fallback() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    limit(&mut renderer, WEAK);
    for scene in &pages() {
        draw_fallbacks(&mut renderer, "a weak GPU", scene);
    }
    assert_eq!(warned(&mut renderer), [(WARN_GLASS_GPU, 1)]);
}

#[test]
fn a_spent_budget_zeroes_and_draws_fallbacks() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    limit(&mut renderer, FLOOR);
    let pages = pages();
    let page = |frame: u32| &pages[frame as usize % 2];
    let glass_frames = draw_up_to_the_switch(&mut renderer, &pages);
    let shown = textures(&renderer);
    // The frame that reads the thirtieth time is itself drawn with fallbacks.
    draw_fallbacks(&mut renderer, "the switch", page(glass_frames));
    assert_zeroed(&mut renderer, &shown);
    assert_eq!(warned(&mut renderer), [(WARN_GLASS_BUDGET, 1)]);
    // Nothing brings the glass back: not fast frames, not the switch the tests use.
    renderer.core.timing.told_glass = Some(ToldTimes::steady(BUDGET_KEPT));
    for frame in 0..4 {
        draw_fallbacks(&mut renderer, "after it", page(frame));
    }
    renderer.core.glass.set_on(true);
    draw_fallbacks(&mut renderer, "asked for again", page(0));
    limit(&mut renderer, FLOOR);
    draw_fallbacks(&mut renderer, "a new limit", page(1));
    assert_eq!(warned(&mut renderer), []);
}

/// A page with one more bar: glass with a lens, as in an active window, or with none, as in an
/// inactive one, or the solid surface of a platform that blurs nothing.
fn page_with_bar(lens: bool, solid: bool) -> Scene {
    let mut scene = Page::new().scene();
    let curve = if lens { 12.0 } else { 0.0 };
    scene.push_glass(Glass {
        bounds: Rect {
            x: 30.0,
            y: 200.0,
            w: 200.0,
            h: 48.0,
        },
        radii: [24.0; 4],
        fallback: BLUE,
        border_width: 0.0,
        border: BLUE,
        blur_px: 12.0,
        sharp_px: 0.0,
        tone: [0.1, 0.8, 0.0, 1.0],
        mix: [0.0; 2],
        lens: GlassLens {
            band_px: curve,
            curve_px: curve,
            blur_share: 1.0,
        },
        rim: GlassRim {
            line: [0.0; 2],
            glow: [0.0; 2],
            line_px: 0.0,
            glow_px: 0.0,
            side_power: 1.0,
            floor: 0.0,
        },
        fallback_only: solid,
        opacity: 1.0,
    });
    scene
}

/// `Env::window_active` and `Env::backdrop_blur_available` change the scene and nothing else
/// (`framebind-host`: `window_active_reaches_the_backend_only_as_a_scene`), so no change of them
/// brings the session's glass back.
#[test]
fn no_window_or_blur_state_brings_the_glass_back() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    limit(&mut renderer, FLOOR);
    let glass_frames = draw_up_to_the_switch(&mut renderer, &pages());
    draw_fallbacks(
        &mut renderer,
        "the switch",
        &pages()[glass_frames as usize % 2],
    );
    renderer.core.timing.told_glass = Some(ToldTimes::steady(BUDGET_KEPT));
    for (what, lens, solid) in [
        ("active", true, false),
        ("inactive", false, false),
        ("active again", true, false),
        ("no blur", true, true),
        ("blur again", true, false),
        ("blur again, inactive", false, false),
    ] {
        draw_fallbacks(&mut renderer, what, &page_with_bar(lens, solid));
    }
}

#[test]
fn frames_far_apart_keep_the_glass() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    limit(&mut renderer, FLOOR);
    renderer.core.timing.told_glass = Some(ToldTimes::every(Duration::from_millis(250), OVER));
    let pages = pages();
    for frame in 0..100 {
        draw_image(&mut renderer, &pages[frame % 2], Vec::new(), PAGE);
    }
    draw_checked(&mut renderer, "a caret's blinks", &pages[0]);
    assert_eq!(warned(&mut renderer), []);
}

#[test]
fn a_frame_is_timed_from_its_draw() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    limit(&mut renderer, FLOOR);
    for scene in &pages() {
        let before = Instant::now();
        draw_image(&mut renderer, scene, Vec::new(), PAGE);
        let slot = renderer.core.last.expect("a frame was drawn");
        let work = renderer.core.slots[slot].glass.as_ref();
        let drawn = work.expect("it blurred").drawn;
        assert!(before <= drawn && drawn <= Instant::now());
    }
}

#[test]
fn a_skipped_frame_leaves_the_zeroing_to_the_next() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    limit(&mut renderer, FLOOR);
    let pages = pages();
    let frame = draw_up_to_the_switch(&mut renderer, &pages) as usize;
    let shown = textures(&renderer);
    let mut late = Late(surface(SIDE));
    let skipped = renderer
        .core
        .draw(&mut late, &pages[frame % 2], Vec::new(), PAGE);
    skipped.expect("a skipped frame is no error");
    assert_eq!(
        warned(&mut renderer),
        [(WARN_GLASS_BUDGET, 1), (WARN_ACQUIRE_TIMEOUT, 1)]
    );
    assert!(holds_pixels(&mut renderer, &shown[0]), "nothing ran yet");
    draw_fallbacks(&mut renderer, "the next frame", &pages[frame % 2]);
    assert_zeroed(&mut renderer, &shown);
}

#[test]
fn a_second_window_ends_its_glass_too() {
    let (Some(mut first), Some(mut second)) = (renderer(), renderer()) else {
        return;
    };
    limit(&mut first, FLOOR);
    limit(&mut second, FLOOR);
    let pages = pages();
    // The second window keeps its backdrop from here on, so it reads no time that could end its glass.
    for _ in 0..=FRAMES_IN_FLIGHT {
        draw_checked(&mut second, "before", &pages[0]);
    }
    assert!(!blurred(&second), "a kept backdrop");
    let shown = textures(&second);
    let frame = draw_up_to_the_switch(&mut first, &pages) as usize;
    draw_fallbacks(&mut first, "the switch", &pages[frame % 2]);
    draw_fallbacks(&mut second, "the other window", &pages[0]);
    assert_zeroed(&mut second, &shown);
    assert_eq!(warned(&mut second), [], "noted once, by the first");
}

#[test]
fn only_timed_glass_frames_count() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    limit(&mut renderer, FLOOR);
    renderer.core.timing.told_glass = Some(ToldTimes::steady(OVER));
    let pages = pages();
    // Kept backdrops: one frame of these did glass work.
    for _ in 0..2 * GLASS_BUDGET_FRAMES {
        draw_image(&mut renderer, &pages[0], Vec::new(), PAGE);
    }
    draw_checked(&mut renderer, "kept backdrops", &pages[0]);
    // Uploads share the pass's command buffer, so its time is not the pass's.
    for frame in 0..2 * GLASS_BUDGET_FRAMES as usize {
        draw_image(&mut renderer, &pages[frame % 2], atlas_uploads(), PAGE);
    }
    draw_checked(&mut renderer, "uploads", &pages[1]);
    assert_eq!(warned(&mut renderer), []);
}

#[test]
fn the_off_screen_renderer_has_no_budget() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.core.timing.told_glass = Some(ToldTimes::steady(OVER));
    let pages = pages();
    for frame in 0..2 * GLASS_BUDGET_FRAMES as usize {
        draw_image(&mut renderer, &pages[frame % 2], Vec::new(), PAGE);
    }
    draw_checked(&mut renderer, "no limit", &pages[0]);
}

#[test]
fn a_time_a_report_read_still_counts() {
    with_gpu(|gpu| {
        let new_buffer = || gpu.queue.commandBuffer().expect("a command buffer");
        let ended = || {
            let buffer = new_buffer();
            buffer.commit();
            buffer.waitUntilCompleted();
            buffer
        };
        let mut timing = Timing::default();
        timing.set_on(true);
        // Taken before it completed, so it is kept, and a report reads it first.
        let late = new_buffer();
        let [first, second] = [Instant::now(), Instant::now() + Duration::from_secs(1)];
        assert_eq!(
            timing.take_glass_buffer(late.clone(), first, true),
            [None; 2]
        );
        late.commit();
        late.waitUntilCompleted();
        let reported = timing.glass_gpu_ns();
        // A GPU that reports no time leaves both sides at `None`.
        let [earlier, this] = timing.take_glass_buffer(ended(), second, true);
        let of_first = |gpu_ns| GlassTime {
            drawn: first,
            gpu_ns,
        };
        assert_eq!(earlier, reported.map(of_first));
        assert!(this.is_none_or(|time| time.drawn == second));
        let once = timing.take_glass_buffer(ended(), second, true)[0];
        assert_eq!(once, None, "once");
        // Kept, and read by the next take: the time is of the kept buffer's frame.
        let late = new_buffer();
        let [earlier, _] = timing.take_glass_buffer(late.clone(), first, true);
        assert_eq!(earlier, None);
        late.commit();
        late.waitUntilCompleted();
        let [earlier, _] = timing.take_glass_buffer(ended(), second, true);
        assert!(earlier.is_none_or(|time| time.drawn == first));
        // With no report and no limit nothing is read.
        let off = Timing::default();
        assert_eq!(off.take_glass_buffer(ended(), first, false), [None; 2]);
    });
}

/// Rule 11 with the report off: the time read for the budget touches no heap, as the report's does not.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "objc2's debug-build message checks allocate on Metal calls with a struct argument; run with --release"
)]
fn a_steady_frame_allocates_nothing_within_budget() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    limit(&mut renderer, FLOOR);
    renderer.core.timing.told_glass = Some(ToldTimes::steady(BUDGET_KEPT));
    let pages = pages();
    for frame in 0..4 {
        renderer
            .draw(&pages[frame % 2], Vec::new(), PAGE)
            .expect("warm-up");
    }
    let ops = heap_ops(|| {
        for frame in 0..4 {
            renderer
                .draw(&pages[frame % 2], Vec::new(), PAGE)
                .expect("a frame");
        }
    });
    assert!(blurred(&renderer));
    assert_eq!(ops, 0);
}

#[test]
#[ignore = "a measurement, run by hand"]
fn glass_time_read_cost() {
    with_gpu(|gpu| {
        let buffer = gpu.queue.commandBuffer().expect("a command buffer");
        buffer.commit();
        buffer.waitUntilCompleted();
        let timing = Timing::default();
        for timed in [false, true, false, true] {
            const READS: u32 = 1_000_000;
            let start = Instant::now();
            for _ in 0..READS {
                std::hint::black_box(timing.take_glass_buffer(buffer.clone(), start, timed));
            }
            let ns = start.elapsed().as_nanos() / u128::from(READS);
            println!("glass time read | timed {timed} | {ns} ns a frame");
        }
    });
}

/// What this machine's GPU gets: its families, and the frame at which its own times end the glass.
#[test]
#[ignore = "a measurement, run by hand"]
fn glass_session_of_this_gpu() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let core = &mut renderer.core;
    core.glass.limit_on(&core.gpu.device, &mut core.warnings);
    renderer.set_report(true);
    let pages = pages();
    let mut ended = None;
    let mut times = Vec::new();
    for frame in 0..600 {
        draw_image(&mut renderer, &pages[frame % 2], Vec::new(), PAGE);
        times.extend(renderer.core.timing.glass_gpu_ns());
        if ended.is_none() && !renderer.core.glass.is_timed() {
            ended = Some(frame);
        }
    }
    times.sort_unstable();
    println!(
        "glass session | mac2 {} apple {} | ended at frame {ended:?} | glass ns least {:?} median {:?} of {} | {:?}",
        renderer.core.gpu.device.supportsFamily(MTLGPUFamily::Mac2),
        apple_family(&renderer.core.gpu.device),
        times.first(),
        times.get(times.len() / 2),
        times.len(),
        warned(&mut renderer),
    );
}

/// The glass time of a full-screen sheet, the heaviest page, by the pause between two frames: a GPU with
/// little to do lowers its clock.
#[test]
#[ignore = "a measurement, run by hand"]
fn glass_time_by_gap() {
    let phone = Size { w: 1206, h: 2622 };
    let sheet = Rect {
        x: 0.0,
        y: 0.0,
        w: 1206.0,
        h: 2622.0,
    };
    let scenes = [PAGE, BLUE].map(|first| timed_scene(phone, &[sheet], first));
    for gap_ms in [8, 16, 50, 100, 250, 500, 1000] {
        let Some(mut renderer) = metal_or_skip(|| Renderer::new(phone)) else {
            return;
        };
        renderer.set_report(true);
        let mut times = Vec::new();
        for frame in 0..60 {
            let scene = &scenes[frame % 2];
            renderer.draw(scene, Vec::new(), PAGE).expect("the frame");
            std::thread::sleep(Duration::from_millis(gap_ms));
            renderer.core.timing.finish_kept_buffer();
            // The first frames follow the making of the pipelines.
            if frame >= 10 {
                times.extend(renderer.core.timing.glass_gpu_ns());
            }
        }
        let runs = times.split(|&ns| ns <= BUDGET_KEPT);
        let longest = runs.map(<[u64]>::len).max().unwrap_or(0);
        times.sort_unstable();
        let us = |at: usize| times.get(at).map_or(0, |ns| ns / 1_000);
        let count = times.len();
        let over = times.iter().filter(|&&ns| ns > BUDGET_KEPT).count();
        println!(
            "glass by gap | {gap_ms} ms | least {} median {} 9 in 10 {} most {} us | {over} of {count} over, {longest} in a row",
            us(0),
            us(count / 2),
            us(count * 9 / 10),
            us(count.saturating_sub(1)),
        );
    }
}
