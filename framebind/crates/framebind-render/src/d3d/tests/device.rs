//! The device tests (Windows), most of them on WARP. They need the shaders' bytecode.

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R16G16B16A16_UINT, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32_UINT,
    DXGI_FORMAT_R32G32B32A32_FLOAT,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_WAIT_TIMEOUT,
};

use super::super::layout::{FORMAT_F32, FORMAT_F32X4, FORMAT_U16X4, FORMAT_U32};
use super::super::output::Offscreen;
use super::super::renderer::{Renderer, open_offscreen};
use super::super::{D3dDevice, WAIT_TIMED_OUT};
use super::{DEVICE_REMOVED, DEVICE_RESET, fail_next_finish, refuse_picture_creates};
use crate::alloc_count::heap_ops;
use crate::backend::{PictureUpload, RenderError, TextureSlot, TextureUpload};
use crate::color::Rgba;
use crate::cost::ClipRouting;
use crate::draw_plan::FrameLayout;
use crate::draw_plan::GlassForm;
use crate::geometry::Size;
use crate::picture_plan::WARN_PICTURE_CREATE_FAILED;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::{ColorGlyph, Glyph, Line, Picture, Quad, Scene, Shadow};
use crate::test_support::rect;
use crate::testing::reference::{ReferenceAtlases, compare_rgba, render};
use crate::warnings::WARN_STAGE_NEEDS;

/// The largest channel difference WARP may show against the CPU reference.
const MAX_CHANNEL_DELTA: u8 = 4;

const SURFACE: Size = Size { w: 64, h: 64 };
const CLEAR: Rgba = Rgba(10, 20, 30, 255);

fn warp() -> Renderer<Offscreen> {
    warp_with(&RendererConfig::new())
}

fn warp_with(config: &RendererConfig) -> Renderer<Offscreen> {
    open_offscreen(SURFACE, D3dDevice::Warp, config).unwrap_or_else(|e| panic!("WARP opens: {e}"))
}

/// One of each kind, with a glyph at its size and one scaled. The glass surface is its fallback
/// quad.
fn every_kind_scene() -> Scene {
    let source = rect(0.0, 0.0, 8.0, 8.0);
    let mut scene = Scene::default();
    scene.push_quad(Quad {
        bounds: rect(2.0, 2.0, 20.0, 20.0),
        radii: [4.0; 4],
        fill: Rgba(200, 40, 40, 255),
        border_width: 1.0,
        border: Rgba(255, 255, 255, 255),
    });
    scene.push_shadow(Shadow {
        bounds: rect(30.0, 4.0, 16.0, 16.0),
        radius: 3.0,
        blur: 4.0,
        color: Rgba(0, 0, 0, 160),
    });
    scene.push_line(Line {
        from: [4.0, 30.0],
        to: [58.0, 36.0],
        width: 3.0,
        color: Rgba(40, 200, 40, 255),
    });
    scene.push_glyph(Glyph {
        bounds: rect(4.0, 44.0, 8.0, 8.0),
        uv: source,
        color: Rgba(255, 255, 255, 255),
    });
    scene.push_glyph(Glyph {
        bounds: rect(16.0, 40.0, 16.0, 16.0),
        uv: source,
        color: Rgba(255, 255, 0, 255),
    });
    scene.push_color_glyph(ColorGlyph {
        bounds: rect(40.0, 40.0, 16.0, 16.0),
        uv: source,
        opacity: 255,
    });
    scene.push_picture(Picture {
        bounds: rect(46.0, 22.0, 14.0, 10.0),
        uv: source,
        radii: [2.0; 4],
        opacity: 255,
        texture: TextureSlot::new(5),
        generation: 1,
        opaque: false,
        secret: false,
    });
    scene.push_glass(crate::test_support::glass_at(rect(44.0, 4.0, 16.0, 12.0)));
    scene
}

/// Every kind, then an opaque card over the left half that hides part of what came before.
fn covered_scene() -> Scene {
    let mut scene = every_kind_scene();
    scene.push_quad(Quad {
        bounds: rect(0.0, 10.0, 30.0, 40.0),
        radii: [0.0; 4],
        fill: Rgba(30, 90, 160, 255),
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
    });
    scene
}

/// The stage choices with the layout each draws in and the warning it counts: the default, depth
/// turned off by the lab, the opaque path off, every stage off, and the opaque path without the
/// clamped set it needs.
fn stage_choices() -> [(RendererConfig, FrameLayout, Option<&'static str>); 5] {
    let off = StageChoice::Off;
    let default = RendererConfig::new();
    let runs = default.with_depth(false).with_lab_override(true);
    let clamped_only = default.with_stage(RendererStage::OpaquePath, off);
    let position_only = clamped_only.with_stage(RendererStage::ClampedClip, off);
    let opaque_without_clamp = default.with_stage(RendererStage::ClampedClip, off);
    [
        (default, FrameLayout::Depth, None),
        (runs, FrameLayout::Runs, None),
        (clamped_only, FrameLayout::Plain, None),
        (position_only, FrameLayout::Plain, None),
        (
            opaque_without_clamp,
            FrameLayout::Plain,
            Some(WARN_STAGE_NEEDS),
        ),
    ]
}

/// Both atlases filled, and a picture in slot 5.
fn uploads() -> Vec<TextureUpload> {
    let grey = (0..64u8).map(|i| i * 4 + 3).collect();
    let color = (0..=255u8).map(|i| i ^ 0x5A).collect();
    let picture = (0..=255u8)
        .map(|i| if i % 4 == 3 { 255 } else { i })
        .collect();
    vec![
        TextureUpload::Resize(8),
        TextureUpload::Region {
            x: 0,
            y: 0,
            w: 8,
            h: 8,
            data: grey,
        },
        TextureUpload::ColorResize(8),
        TextureUpload::ColorRegion {
            x: 0,
            y: 0,
            w: 8,
            h: 8,
            data: color,
        },
        TextureUpload::Picture(PictureUpload::Create {
            slot: TextureSlot::new(5),
            width: 8,
            height: 8,
            opaque: true,
            pixels: picture,
        }),
    ]
}

fn draw(renderer: &mut Renderer<Offscreen>, scene: &Scene, uploads: Vec<TextureUpload>) -> Vec<u8> {
    renderer.draw(scene, uploads, CLEAR).expect("drawn");
    let warnings = renderer.take_warnings();
    assert!(warnings.is_empty(), "{warnings:?}");
    renderer.read_image().expect("read back").pixels
}

#[test]
fn the_dxgi_codes_and_formats_match_the_bindings() {
    assert_eq!(DEVICE_REMOVED, DXGI_ERROR_DEVICE_REMOVED.0);
    assert_eq!(DEVICE_RESET, DXGI_ERROR_DEVICE_RESET.0);
    assert_eq!(WAIT_TIMED_OUT, DXGI_ERROR_WAIT_TIMEOUT.0);
    assert_eq!(FORMAT_F32X4, DXGI_FORMAT_R32G32B32A32_FLOAT.0 as u32);
    assert_eq!(FORMAT_F32, DXGI_FORMAT_R32_FLOAT.0 as u32);
    assert_eq!(FORMAT_U16X4, DXGI_FORMAT_R16G16B16A16_UINT.0 as u32);
    assert_eq!(FORMAT_U32, DXGI_FORMAT_R32_UINT.0 as u32);
}

#[test]
fn warp_draws_every_kind_as_the_reference_does() {
    let mut renderer = warp();
    let scene = every_kind_scene();
    let uploads = uploads();
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&uploads);
    let drawn = draw(&mut renderer, &scene, uploads);
    let reference = render(&scene, CLEAR, SURFACE, &atlases).image;
    let difference = compare_rgba(&reference.pixels, &drawn, SURFACE.w);
    assert!(
        difference.max_channel_delta <= MAX_CHANNEL_DELTA,
        "{difference:?}"
    );
    // Not the clear alone.
    assert_ne!(drawn, draw(&mut warp(), &Scene::default(), Vec::new()));
}

#[test]
fn warp_draws_each_stage_choice_as_the_reference_does() {
    let scene = covered_scene();
    let mut atlases = ReferenceAtlases::new();
    atlases.apply(&uploads());
    let reference = render(&scene, CLEAR, SURFACE, &atlases).image;
    for (config, layout, warning) in stage_choices() {
        let mut renderer = warp_with(&config);
        renderer.draw(&scene, uploads(), CLEAR).expect("drawn");
        let kinds: Vec<&str> = renderer.take_warnings().iter().map(|w| w.kind).collect();
        assert_eq!(kinds, Vec::from_iter(warning), "{config:?}");
        let drawn = renderer.read_image().expect("read back").pixels;
        assert_eq!(renderer.parts.layout, layout, "{config:?}");
        let difference = compare_rgba(&reference.pixels, &drawn, SURFACE.w);
        assert!(
            difference.max_channel_delta <= MAX_CHANNEL_DELTA,
            "{layout:?}: {difference:?}"
        );
    }
}

/// As Vulkan's: the clip routing of the set in use, and no opaque path.
#[test]
fn the_report_prices_the_scene_as_vulkan_does() {
    let scene = covered_scene();
    for (config, layout, _) in stage_choices() {
        let mut renderer = warp_with(&config);
        renderer.parts.timing.set_on(true);
        renderer.draw(&scene, uploads(), CLEAR).expect("drawn");
        let cost = renderer.frame_report(Some(&scene)).expect("a report").cost;
        let routing = if renderer.parts.stages.clamped {
            ClipRouting::Clamped {
                kept_lines: u32::MAX,
            }
        } else {
            ClipRouting::FragmentTest
        };
        let wanted = scene.cost_routed(SURFACE, routing, GlassForm::Fallback);
        assert_eq!(cost, wanted, "{layout:?}");
        assert_eq!(cost.opaque_flat.instances, 0, "{layout:?}");
        assert_eq!(cost.hidden.instances, 0, "{layout:?}");
    }
}

#[test]
fn a_steady_frame_allocates_nothing() {
    let mut renderer = warp();
    renderer.parts.timing.set_on(true);
    let scene = every_kind_scene();
    renderer
        .draw(&scene, uploads(), CLEAR)
        .expect("first frame");
    for _ in 0..4 {
        renderer
            .draw(&scene, Vec::new(), CLEAR)
            .expect("warm-up frame");
    }
    let ops = heap_ops(|| {
        renderer
            .draw(&scene, Vec::new(), CLEAR)
            .expect("steady frame");
        assert!(renderer.frame_report(Some(&scene)).is_some());
    });
    assert_eq!(ops, 0);
}

#[test]
fn a_wipe_of_the_ring_reaches_every_frames_instances() {
    let mut renderer = warp();
    let scene = every_kind_scene();
    let mut mapped = Vec::new();
    renderer
        .draw(&scene, uploads(), CLEAR)
        .expect("first frame");
    for _ in 0..5 {
        // Not waited for: a ring that takes new memory while the GPU reads the old shows here.
        renderer.draw(&scene, Vec::new(), CLEAR).expect("a frame");
        let (at, zeroed) = renderer.parts.ring.memory(&renderer.parts.gpu);
        assert!(!zeroed, "the frame's instances are in it");
        mapped.push(at);
    }
    renderer.wipe_ring().expect("wiped");
    let (at, zeroed) = renderer.parts.ring.memory(&renderer.parts.gpu);
    assert!(zeroed, "both halves");
    assert!(mapped.iter().all(|&earlier| earlier == at), "one memory");
    // The ring still works after a wipe.
    let drawn = draw(&mut renderer, &scene, Vec::new());
    assert_ne!(drawn, draw(&mut warp(), &Scene::default(), Vec::new()));
}

#[test]
fn device_removed_maps_to_device() {
    let mut renderer = warp();
    let scene = every_kind_scene();
    renderer
        .draw(&scene, uploads(), CLEAR)
        .expect("first frame");
    fail_next_finish(DXGI_ERROR_DEVICE_REMOVED.0);
    let failed = renderer.draw(&scene, Vec::new(), CLEAR);
    assert!(
        matches!(failed, Err(RenderError::Device(code)) if code == DXGI_ERROR_DEVICE_REMOVED.0),
        "{failed:?}"
    );
    let again = renderer.draw(&scene, Vec::new(), CLEAR);
    assert!(matches!(again, Err(RenderError::Device(code)) if code == DEVICE_REMOVED));
}

#[test]
fn a_refused_picture_marks_its_slot_failed() {
    let mut renderer = warp();
    refuse_picture_creates(true);
    let drawn = renderer.draw(&every_kind_scene(), uploads(), CLEAR);
    refuse_picture_creates(false);
    drawn.expect("the frame goes on");
    assert!(
        renderer
            .take_warnings()
            .iter()
            .any(|warning| warning.kind == WARN_PICTURE_CREATE_FAILED)
    );
    assert!(
        renderer
            .take_failed_pictures()
            .contains(TextureSlot::new(5))
    );
}
