//! The device tests (Windows): WARP draws every kind the backend draws as the CPU reference does, a
//! steady frame allocates nothing, a removed device fails as `Device`, a refused picture marks its slot
//! failed, and the bindings' constants are the ones the pure code names. A build with no bytecode
//! fails them at the renderer's open (`d3d shaders not compiled`): they are the bytecode's first
//! users. GitHub's Windows machine runs them: `cargo test -p framebind-render --lib d3d::tests::device`
//! (and `--release` for the heap test).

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
use crate::geometry::{Rect, Size};
use crate::picture_plan::WARN_PICTURE_CREATE_FAILED;
use crate::scene::{ColorGlyph, Glyph, Line, Picture, Quad, Scene, Shadow};
use crate::testing::reference::{ReferenceAtlases, compare_rgba, render};

/// The largest channel difference WARP may show against the CPU reference: the maintainer's bound
/// for Metal on the scene set (D-RENDER-24), which the gallery's Direct3D bound tests hold too.
const MAX_CHANNEL_DELTA: u8 = 4;

const SURFACE: Size = Size { w: 64, h: 64 };
const CLEAR: Rgba = Rgba(10, 20, 30, 255);

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn warp() -> Renderer<Offscreen> {
    open_offscreen(SURFACE, D3dDevice::Warp).unwrap_or_else(|e| panic!("WARP opens: {e}"))
}

/// One of each kind the backend draws: a rounded quad with a border, a shadow, a line, a glyph at
/// its size and one scaled, a colour glyph, a picture and a glass surface (its fallback quad).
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

/// Both atlases a texture of 8 texels a side with a full region of known bytes, and an 8 by 8
/// picture in slot 5.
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

/// Draws `scene` with `uploads` and reads the frame back.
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
    // Not the clear alone: the frame drew.
    assert_ne!(drawn, draw(&mut warp(), &Scene::default(), Vec::new()));
}

/// Rule 11: a steady frame makes no Rust heap operation, with the frame report on. Run it in a
/// release build on the PC as well: `cargo test -p framebind-render --release --lib
/// a_steady_frame_allocates_nothing`.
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

/// The ring keeps one memory for every frame, so a purge's wipe reaches what each of them wrote.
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
    // And the ring draws on after it.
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
    // Every later frame fails the same way, so the host drops the backend.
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
