//! The whole glass pass on Metal: the frames against the CPU reference, when a backdrop is blurred
//! again and when it is not, what the targets hold and when they go, and the frame's two command
//! buffers.

use std::mem::size_of;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandQueue, MTLPixelFormat, MTLTexture};

use super::super::Renderer;
use super::super::glass::{GLASS_TARGET_IDLE_NS, GlassPass, WARN_GLASS_PASS_FAILED};
use super::super::leak::leaked_by;
use super::super::render_core::{GlassWork, Slot};
use super::{
    MAX_METAL_CHANNEL_DELTA, atlas_uploads, draw_image, every_kind_scene, level_counts,
    metal_or_skip, surface, with_gpu, with_short_waits,
};
use crate::alloc_count::heap_ops;
use crate::color::Rgba;
use crate::damage::FrameFacts;
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::geometry::Rect;
use crate::instances::QuadInstance;
use crate::scene::{Glass, GlassBand, GlassLift, Quad, Scene};
use crate::test_support::{glass_at, glass_page, rect};
use crate::testing::reference::{Image, ReferenceAtlases, render, render_glass};
use crate::warnings::WarningLog;

type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

const SIDE: u32 = 400;
const PAGE: Rgba = Rgba(236, 238, 244, 255);
const RED: Rgba = Rgba(210, 40, 30, 255);
const BLUE: Rgba = Rgba(30, 60, 210, 255);

fn renderer() -> Option<Renderer> {
    metal_or_skip(|| Renderer::new(surface(SIDE)))
}

fn plain(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    }
}

/// Two bars of glass over a striped page, a card of `card` under the upper one, a label of `label` on
/// it, and a square of `far` outside both reaches.
struct Page {
    card: Rgba,
    label: Rgba,
    far: Rgba,
    upper: Glass,
    lower: Option<Glass>,
}

impl Page {
    fn new() -> Page {
        Page {
            card: RED,
            label: Rgba(0, 0, 0, 255),
            far: RED,
            upper: glass_at(rect(20.0, 10.0, 300.0, 44.0)),
            lower: Some(glass_at(rect(60.5, 340.25, 250.0, 40.0))),
        }
    }

    fn scene(&self) -> Scene {
        let mut scene = Scene::default();
        for i in 0..20u8 {
            let shade = Rgba(40 + 10 * i, 90, 230 - 10 * i, 255);
            scene.push_quad(plain(rect(0.0, 20.0 * f32::from(i), 400.0, 9.0), shade));
        }
        scene.push_quad(plain(rect(40.0, 30.0, 120.0, 60.0), self.card));
        scene.push_quad(plain(rect(380.0, 195.0, 10.0, 10.0), self.far));
        scene.push_glass(self.upper);
        if let Some(lower) = self.lower {
            scene.push_glass(lower);
        }
        scene.push_quad(plain(rect(150.0, 24.0, 60.0, 12.0), self.label));
        scene
    }
}

/// What the renderer's last frame did: `true` when it drew and blurred a backdrop.
fn blurred(renderer: &Renderer) -> bool {
    let slot = renderer.core.last.expect("a frame was drawn");
    renderer.core.slots[slot].glass.is_some()
}

/// The frame of `page` on `renderer`, held to the reference's within the Metal bound.
fn draw_checked(renderer: &mut Renderer, what: &str, scene: &Scene) -> Image {
    let image = draw_image(renderer, scene, Vec::new(), PAGE);
    assert_close(what, scene, &image);
    image
}

fn assert_close(what: &str, scene: &Scene, image: &Image) {
    let size = surface(SIDE);
    let reference = render_glass(scene, PAGE, size, &ReferenceAtlases::new());
    let counts = level_counts(&reference.pixels, &image.pixels);
    println!(
        "metal glass pass | {what} | d1={} d2={} above={} largest={}",
        counts.at_least_1, counts.at_least_2, counts.above_bound, counts.largest
    );
    assert_eq!(
        counts.above_bound, 0,
        "{what}: pixels over {MAX_METAL_CHANNEL_DELTA} levels, the largest {}",
        counts.largest
    );
}

/// The textures of every target the renderer holds.
fn textures(renderer: &Renderer) -> Vec<Texture> {
    renderer.core.glass.textures()
}

fn holds_pixels(renderer: &mut Renderer, texture: &Texture) -> bool {
    let bytes = renderer.read_texture(texture).expect("the texture reads");
    bytes.iter().any(|byte| *byte != 0)
}

fn assert_zeroed(renderer: &mut Renderer, textures: &[Texture]) {
    for (i, texture) in textures.iter().enumerate() {
        assert!(!holds_pixels(renderer, texture), "texture {i} holds pixels");
    }
}

#[test]
fn glass_frames_match_the_reference() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let page = Page::new();
    draw_checked(&mut renderer, "two bars", &page.scene());
    let none = GlassBand {
        width_px: 0.0,
        alpha: 0.0,
    };
    let neutral = GlassLift {
        contrast: 1.0,
        brightness: 1.0,
    };
    for (name, upper) in [
        (
            "no blur",
            Glass {
                blur_px: 0.5,
                lens_px: 11.0,
                saturation: 1.0,
                lift: neutral,
                ..page.upper
            },
        ),
        (
            "no lens or light",
            Glass {
                lens_px: 0.0,
                highlight_width_px: 0.0,
                specular: none,
                glow: none,
                ..page.upper
            },
        ),
        (
            "the widest blur",
            Glass {
                blur_px: 90.0,
                ..page.upper
            },
        ),
        (
            "half faded",
            Glass {
                opacity: 0.5,
                ..page.upper
            },
        ),
        (
            "round ends",
            Glass {
                radii: [22.0; 4],
                lens_px: 30.0,
                ..page.upper
            },
        ),
        (
            "thinner than its blur",
            Glass {
                bounds: rect(100.3, 150.7, 9.0, 120.0),
                ..page.upper
            },
        ),
        (
            "past the edge",
            Glass {
                bounds: rect(-30.0, 180.0, 200.0, 60.0),
                ..page.upper
            },
        ),
    ] {
        let page = Page {
            upper,
            ..Page::new()
        };
        draw_checked(&mut renderer, name, &page.scene());
    }
}

#[test]
fn surfaces_of_two_blurs_share_a_target() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // One surface with no blur, one whose blur turns round half way down, one with the deepest.
    let mut scene = Page {
        upper: Glass {
            blur_px: 0.0,
            ..Page::new().upper
        },
        ..Page::new()
    }
    .scene();
    scene.push_glass(Glass {
        blur_px: 6.0,
        ..glass_at(rect(40.0, 150.0, 120.0, 40.0))
    });
    draw_checked(&mut renderer, "three blurs", &scene);
    let plan = renderer.core.glass.plan().expect("a plan");
    let levels: Vec<u8> = plan.surfaces().iter().map(|s| s.plan.levels()).collect();
    assert_eq!((plan.layers().len(), levels), (1, vec![1, 4, 2]));
}

#[test]
fn each_backdrop_stays_in_its_place() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    // A card under the upper bar, then a wide one that only the lower bar's blur reaches. In the target
    // the lower bar's place is to the right of the upper one's, and the wide card begins far to the left
    // of what that bar shows: drawn past its place, it would cover the first card.
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 300.0, 60.0), RED));
    scene.push_quad(plain(rect(0.0, 150.0, 400.0, 250.0), BLUE));
    for bounds in [
        rect(20.0, 10.0, 300.0, 44.0),
        rect(250.5, 340.25, 140.0, 40.0),
    ] {
        scene.push_glass(glass_at(bounds));
    }
    draw_checked(&mut renderer, "a wide card under the lower bar", &scene);
    let plan = renderer.core.glass.plan().expect("a plan");
    assert_eq!((plan.layers().len(), plan.surfaces().len()), (1, 2));
}

#[test]
fn every_kind_lies_under_glass() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    let mut scene = every_kind_scene();
    scene.push_glass(Glass {
        blur_px: 0.0,
        tint: Rgba(255, 255, 255, 20),
        ..glass_at(rect(0.0, 0.0, 64.0, 64.0))
    });
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&atlas_uploads());
    let image = draw_image(&mut renderer, &scene, atlas_uploads(), PAGE);
    let reference = render_glass(&scene, PAGE, surface(64), &atlases);
    let counts = level_counts(&reference.pixels, &image.pixels);
    assert_eq!(counts.above_bound, 0, "the largest {}", counts.largest);
    // The backdrop read the atlases of its own frame: without them the glyphs are missing.
    let bare = render_glass(&scene, PAGE, surface(64), &ReferenceAtlases::new());
    assert!(level_counts(&bare.pixels, &image.pixels).above_bound > 0);
}

#[test]
fn a_ringful_of_layers_draws_the_fallbacks() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(96))) else {
        return;
    };
    // Four surfaces, one only a fallback, some under others.
    let scene = glass_page(true);
    let image = draw_image(&mut renderer, &scene, Vec::new(), PAGE);
    let reference = render_glass(&scene, PAGE, surface(96), &ReferenceAtlases::new());
    let counts = level_counts(&reference.pixels, &image.pixels);
    assert_eq!(counts.above_bound, 0, "the largest {}", counts.largest);
}

#[test]
fn unchanged_backdrop_encodes_no_pass() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut page = Page::new();
    let mut step = |page: &Page, what: &str| {
        draw_checked(&mut renderer, what, &page.scene());
        blurred(&renderer)
    };
    assert!(step(&page, "first"), "the first frame");
    assert!(!step(&page, "again"), "the same frame");
    page.far = BLUE;
    assert!(!step(&page, "far"), "a change outside both reaches");
    page.label = BLUE;
    assert!(!step(&page, "label"), "a change on the glass");
    page.upper.tint = Rgba(255, 220, 0, 90);
    assert!(!step(&page, "tint"), "another tint over the same backdrop");
    page.card = BLUE;
    assert!(step(&page, "card"), "a change under a bar");
    assert!(!step(&page, "card again"), "and the same again");
}

#[test]
fn a_frame_that_dropped_instances_keeps_no_blur() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let frame_bytes = RING_BYTES / u64::from(FRAMES_IN_FLIGHT);
    let mut crowded = Scene::default();
    for _ in 0..frame_bytes / size_of::<QuadInstance>() as u64 + 1 {
        crowded.push_quad(plain(rect(385.0, 200.0, 5.0, 5.0), BLUE));
    }
    crowded.push_quad(plain(rect(40.0, 30.0, 120.0, 60.0), RED));
    crowded.push_glass(Page::new().upper);
    for _ in 0..2 {
        renderer
            .draw(&crowded, Vec::new(), PAGE)
            .expect("an oversized frame draws");
        assert!(
            blurred(&renderer),
            "a frame after one that dropped instances blurs again"
        );
    }
}

#[test]
fn an_atlas_upload_blurs_again() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Page::new().scene();
    for (uploads, expected) in [
        (Vec::new(), true),
        (atlas_uploads(), true),
        (Vec::new(), false),
    ] {
        let image = draw_image(&mut renderer, &scene, uploads, PAGE);
        assert_close("after an upload", &scene, &image);
        assert_eq!(blurred(&renderer), expected);
    }
}

#[test]
fn nothing_drawn_after_reaches_the_backdrop() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let page = Page::new();
    draw_checked(&mut renderer, "before", &page.scene());
    let first = textures(&renderer)[0].clone();
    let before = renderer.read_texture(&first).expect("the target");
    // A field drawn on the bar, after it: over it and inside its reach.
    let mut scene = page.scene();
    scene.push_quad(plain(rect(0.0, 0.0, 400.0, 80.0), Rgba(255, 0, 255, 255)));
    draw_image(&mut renderer, &scene, Vec::new(), PAGE);
    assert!(!blurred(&renderer), "the backdrop is the same");
    renderer.core.glass.retire_all();
    draw_image(&mut renderer, &scene, Vec::new(), PAGE);
    assert!(blurred(&renderer), "drawn again");
    let again = textures(&renderer)[0].clone();
    let after = renderer.read_texture(&again).expect("the target");
    assert!(before == after, "the backdrop holds nothing of it");
}

#[test]
fn a_fallback_for_a_secret_leaves_no_blur() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let mut page = Page::new();
    draw_checked(&mut renderer, "glass", &page.scene());
    let shown = textures(&renderer);
    assert!(holds_pixels(&mut renderer, &shown[0]), "the blur is there");
    page.upper.fallback_only = true;
    draw_checked(&mut renderer, "the upper bar over a secret", &page.scene());
    assert_zeroed(&mut renderer, &shown);
    // The lower bar is glass, from a target of its own, which the next frame uses again.
    assert!(blurred(&renderer));
    draw_checked(&mut renderer, "the same again", &page.scene());
    assert!(
        !blurred(&renderer),
        "a secret that stays blurs nothing again"
    );
    // Both over a secret: no target is left.
    let shown = textures(&renderer);
    page.lower = page.lower.map(|g| Glass {
        fallback_only: true,
        ..g
    });
    draw_checked(&mut renderer, "both over a secret", &page.scene());
    assert_zeroed(&mut renderer, &shown);
    assert!(!renderer.core.glass.has_targets());
    assert!(!blurred(&renderer));
}

/// Past [`GLASS_TARGET_IDLE_NS`].
const IDLE: Duration = Duration::from_nanos(GLASS_TARGET_IDLE_NS as u64 + 1);

#[test]
fn targets_released_after_idle() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (page, empty) = (Page::new(), Scene::default());
    draw_image(&mut renderer, &page.scene(), Vec::new(), PAGE);
    let shown = textures(&renderer);
    draw_image(&mut renderer, &empty, Vec::new(), PAGE);
    assert!(renderer.core.glass.has_targets(), "kept for a while");
    draw_checked(&mut renderer, "back in time", &page.scene());
    assert!(!blurred(&renderer), "with its blur");
    // Surfaces that all draw their fallback use no target, as no glass does.
    let mut solid = Page::new();
    solid.upper.fallback_only = true;
    solid.lower = None;
    for scene in [empty, solid.scene()] {
        draw_image(&mut renderer, &page.scene(), Vec::new(), PAGE);
        renderer.core.glass.age(IDLE);
        draw_image(&mut renderer, &scene, Vec::new(), PAGE);
        assert!(!renderer.core.glass.has_targets(), "released");
    }
    assert_zeroed(&mut renderer, &shown);
    draw_checked(&mut renderer, "much later", &page.scene());
    assert!(blurred(&renderer));
}

#[test]
fn a_target_in_use_is_not_released() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Page::new().scene();
    draw_image(&mut renderer, &scene, Vec::new(), PAGE);
    for _ in 0..3 {
        renderer.core.glass.age(IDLE / 2);
        draw_image(&mut renderer, &scene, Vec::new(), PAGE);
        assert!(!blurred(&renderer), "kept, with its blur");
    }
}

#[test]
fn a_sheets_target_shrinks_to_a_bars() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(1000))) else {
        return;
    };
    let mut draw = |[w, h]: [f32; 2], by: Duration| {
        let mut scene = Scene::default();
        scene.push_quad(plain(rect(0.0, 0.0, 90.0, 900.0), RED));
        scene.push_glass(glass_at(rect(0.0, 0.0, w, h)));
        renderer.core.glass.age(by);
        let before = textures(&renderer);
        draw_image(&mut renderer, &scene, Vec::new(), PAGE);
        let target = renderer.core.glass.targets()[0].as_ref();
        (target.expect("a target").size().h, before)
    };
    assert_eq!(draw([1000.0, 1000.0], Duration::ZERO).0, 512, "a sheet");
    assert_eq!(
        draw([400.0, 40.0], Duration::ZERO).0,
        512,
        "a bar in the sheet's target"
    );
    assert_eq!(draw([400.0, 40.0], IDLE / 2).0, 512, "for a while");
    let (height, large) = draw([400.0, 40.0], IDLE / 2 + IDLE / 4);
    assert_eq!(height, 128, "then in one of its own");
    assert_zeroed(&mut renderer, &large);
}

/// A scene of one glass surface of `w` by `h` over a red column, on a 1,000-pixel surface.
fn column_scene(w: f32, h: f32) -> Scene {
    let mut scene = Scene::default();
    scene.push_quad(plain(rect(0.0, 0.0, 90.0, 900.0), RED));
    scene.push_glass(glass_at(rect(0.0, 0.0, w, h)));
    scene
}

#[test]
fn a_grown_target_zeroes_the_old_one() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(1000))) else {
        return;
    };
    draw_image(&mut renderer, &column_scene(400.0, 40.0), Vec::new(), PAGE);
    let bar = textures(&renderer);
    assert!(holds_pixels(&mut renderer, &bar[0]), "the bar's blur");
    draw_image(
        &mut renderer,
        &column_scene(1000.0, 1000.0),
        Vec::new(),
        PAGE,
    );
    let height = renderer.core.glass.targets()[0]
        .as_ref()
        .map(|t| t.size().h);
    assert_eq!(height, Some(512), "a sheet's target replaced the bar's");
    assert_zeroed(&mut renderer, &bar);
}

#[test]
fn a_failed_target_turns_the_pass_off() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(1000))) else {
        return;
    };
    let atlases = ReferenceAtlases::new();
    draw_image(&mut renderer, &column_scene(400.0, 40.0), Vec::new(), PAGE);
    renderer.take_warnings();
    let bar = textures(&renderer);
    renderer.core.glass.fail_next_target = true;
    let sheet = column_scene(1000.0, 1000.0);
    for frame in 0..2 {
        let image = draw_image(&mut renderer, &sheet, Vec::new(), PAGE);
        let fallbacks = render(&sheet, PAGE, surface(1000), &atlases).image;
        let counts = level_counts(&fallbacks.pixels, &image.pixels);
        assert_eq!(
            counts.above_bound, 0,
            "frame {frame}: every surface its fallback"
        );
        assert!(!blurred(&renderer) && !renderer.core.glass.has_targets());
    }
    assert_zeroed(&mut renderer, &bar);
    let warnings = renderer.core.warnings.flush();
    let failed = warnings.iter().find(|w| w.kind == WARN_GLASS_PASS_FAILED);
    assert_eq!(failed.map(|w| w.count), Some(1), "noted once: {warnings:?}");
    renderer.core.glass.set_on(true);
    draw_image(&mut renderer, &sheet, Vec::new(), PAGE);
    assert!(!blurred(&renderer), "off for the renderer's life");
}

#[test]
fn a_release_zeroes_the_targets() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Page::new().scene();
    draw_image(&mut renderer, &scene, Vec::new(), PAGE);
    let shown = textures(&renderer);
    renderer.core.release_glass_targets();
    assert!(!renderer.core.glass.has_targets());
    assert_zeroed(&mut renderer, &shown);
    draw_checked(&mut renderer, "after it", &scene);
    assert!(blurred(&renderer), "the keys went with the targets");
}

#[test]
fn drop_clears_the_glass_targets() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    draw_image(&mut renderer, &Page::new().scene(), Vec::new(), PAGE);
    let shown = textures(&renderer);
    assert_eq!(leaked_by(move || drop(renderer)), 0);
    let Some(mut reader) = self::renderer() else {
        return;
    };
    assert_zeroed(&mut reader, &shown);
}

#[test]
fn a_failed_drop_wait_leaks_the_glass_targets() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    draw_image(&mut renderer, &Page::new().scene(), Vec::new(), PAGE);
    let leaked = leaked_by(move || renderer.drop_after_failed_wait());
    assert_eq!(leaked, 1 + 4, "the target texture and one layer's levels");
}

#[test]
fn glass_turned_off_draws_the_fallbacks() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Page::new().scene();
    let atlases = ReferenceAtlases::new();
    let glass = draw_checked(&mut renderer, "on", &scene);
    renderer.core.glass.set_on(false);
    let off = draw_image(&mut renderer, &scene, Vec::new(), PAGE);
    let fallbacks = render(&scene, PAGE, surface(SIDE), &atlases).image;
    assert_eq!(level_counts(&fallbacks.pixels, &off.pixels).above_bound, 0);
    assert!(off != glass && !blurred(&renderer));
    renderer.core.glass.set_on(true);
    draw_checked(&mut renderer, "on again", &scene);
    assert!(
        blurred(&renderer),
        "no blur is trusted across the frames between"
    );
}

#[test]
fn a_failed_frame_trusts_no_target() {
    with_gpu(|gpu| {
        let scene = Page::new().scene();
        let facts = FrameFacts {
            surface: surface(SIDE),
            clear: PAGE,
            atlas_uploaded: false,
        };
        let mut pass = GlassPass::new(MTLPixelFormat::RGBA8Unorm_sRGB);
        let frame = |pass: &mut GlassPass| {
            let mut log = WarningLog::default();
            pass.begin(&gpu.device, &scene, facts, Instant::now(), &mut log)
                .expect("the frame is planned");
            pass.has_backdrops()
        };
        assert!(frame(&mut pass));
        pass.frame_committed();
        assert!(!frame(&mut pass), "the same frame again");
        pass.frame_failed();
        assert!(frame(&mut pass), "after a frame that was not drawn");
    });
}

#[test]
fn a_slot_waits_for_its_glass_buffer() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = Page::new().scene();
    draw_image(&mut renderer, &scene, Vec::new(), PAGE);
    assert!(renderer.core.gpu_is_idle());
    // The frame's own buffer is done, and the glass pass's is one that never runs.
    let slot = renderer.core.last.expect("a frame");
    let never = renderer.core.gpu.queue.commandBuffer().expect("a buffer");
    let done = renderer.core.slots[slot].buffer.take();
    assert!(done.is_some());
    renderer.core.slots[slot] = Slot {
        value: renderer.core.next_value + 1_000_000,
        buffer: done,
        glass: Some(GlassWork::new(never, false)),
    };
    assert!(!with_short_waits(|| renderer.core.gpu_is_idle()));
    renderer.core.slots[slot] = Slot::default();
}

#[test]
fn glass_reports_its_gpu_time_and_reuse() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.core.set_report(true);
    let mut page = Page::new();
    let draw = |renderer: &mut Renderer, page: &Page, uploads| {
        let scene = page.scene();
        renderer.draw(&scene, uploads, PAGE).expect("the frame");
        renderer.read_image().expect("it ended");
        renderer.core.timing.finish_kept_buffer();
        renderer.frame_report(Some(&scene)).expect("asked for")
    };
    // A frame that carried uploads has no glass time of its own.
    for uploads in [atlas_uploads(), Vec::new(), Vec::new()] {
        let report = draw(&mut renderer, &page, uploads);
        assert_eq!(report.glass_gpu_ns, None);
        assert_eq!(report.cost.glass.surfaces, 2);
    }
    page.card = BLUE;
    let report = draw(&mut renderer, &page, Vec::new());
    assert_eq!(report.cost.glass.reused, 0);
    let report = draw(&mut renderer, &page, Vec::new());
    assert_eq!(report.cost.glass.reused, 2);
    let report = draw(&mut renderer, &page, Vec::new());
    let ns = report.glass_gpu_ns.expect("the blurred frame's time");
    assert!(ns > 0 && ns < 1_000_000_000, "{ns}");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "objc2's debug-build message checks allocate on Metal calls with a struct argument; run with --release"
)]
fn a_steady_frame_allocates_nothing_with_glass() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.core.set_report(true);
    let red = Page::new().scene();
    let blue = Page {
        card: BLUE,
        ..Page::new()
    }
    .scene();
    for scene in [&red, &blue, &red, &blue] {
        renderer.draw(scene, Vec::new(), PAGE).expect("warm-up");
    }
    // Every frame blurs again; then none does.
    let moving = heap_ops(|| {
        for scene in [&red, &blue, &red] {
            renderer.draw(scene, Vec::new(), PAGE).expect("a frame");
            assert!(renderer.frame_report(Some(scene)).is_some());
        }
    });
    assert!(blurred(&renderer));
    let still = heap_ops(|| {
        for _ in 0..3 {
            renderer.draw(&red, Vec::new(), PAGE).expect("a frame");
        }
    });
    assert!(!blurred(&renderer));
    assert_eq!((moving, still), (0, 0));
}
