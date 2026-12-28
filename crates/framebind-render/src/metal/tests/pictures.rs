//! Pictures on a real Metal device: what they draw, and what becomes of a slot's texture and its
//! staged bytes. A failed check names counts and slots, never a texel.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLHazardTrackingMode, MTLPixelFormat, MTLResource, MTLStorageMode, MTLTexture};
use objc2_quartz_core::CAMetalLayer;

use super::super::atlas::sampled_texture;
use super::super::backend::MetalBackend;
use super::super::flow::{BufferState, NOT_PERMITTED};
use super::super::owed;
use super::super::released::Released;
use super::super::{METAL_WAIT_TIMED_OUT, Renderer};
use super::layer::backend_over;
use super::{
    CLEAR, assert_within_metal_bound, atlas_uploads, draw_image, every_kind_scene, metal_or_skip,
    quad, surface, with_gpu, with_short_waits, with_told_state,
};
use crate::alloc_count::heap_ops;
use crate::backend::{
    Backend, FramePacket, MAX_PICTURE_SIDE_PX, MAX_PICTURE_TEXTURES, PictureUpload, Purge,
    RenderBackend, RenderError, SlotSet, TextureSlot, TextureUpload, wiped_by,
};
use crate::color::Rgba;
use crate::draw_plan::WARN_PICTURE_MISSING;
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::{Rect, Size};
use crate::picture_plan::{WARN_PICTURE_CREATE_FAILED, WARN_PICTURE_UPLOAD_INVALID};
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::{Picture, Scene};
use crate::test_support::{glass_at, rect, release_picture};
use crate::warnings::WARN_STAGE_NEEDS;

type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// A frame still samples a released photo while the next one clears it. Only Metal's hazard
/// tracking orders the two, and only this test is sure to fail without it.
#[test]
fn metal_tracks_a_sampled_textures_hazards() {
    with_gpu(|gpu| {
        let texture = sampled_texture(
            &gpu.device,
            MTLPixelFormat::RGBA8Unorm,
            [4, 4],
            MTLStorageMode::Private,
        );
        let mode = texture.expect("a texture").hazardTrackingMode();
        assert_ne!(mode, MTLHazardTrackingMode::Untracked);
    });
}

/// Premultiplied texels of a smooth, photo-like picture.
fn texels(width: u32, height: u32, alpha: impl Fn(u32) -> u8) -> Vec<u8> {
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let a = u32::from(alpha(x));
            let ramp = |at: u32, of: u32| (at * 255 / of.max(2).saturating_sub(1)) * a / 255;
            bytes.extend([
                ramp(x, width) as u8,
                ramp(y, height) as u8,
                ramp((x + y) % 7, 7) as u8,
                a as u8,
            ]);
        }
    }
    bytes
}

fn create_of(slot: u32, [width, height]: [u32; 2], pixels: Vec<u8>) -> TextureUpload {
    TextureUpload::Picture(PictureUpload::Create {
        slot: TextureSlot::new(slot),
        width,
        height,
        opaque: false,
        pixels,
    })
}

fn create(slot: u32, side: u32) -> TextureUpload {
    create_of(slot, [side, side], texels(side, side, |_| 255))
}

fn picture(bounds: Rect, uv: Rect, slot: u32) -> Picture {
    Picture {
        bounds,
        uv,
        radii: [0.0; 4],
        opacity: 255,
        texture: TextureSlot::new(slot),
        generation: 1,
        opaque: false,
        secret: false,
    }
}

fn pictures_of(slots: &[u32]) -> Scene {
    let mut scene = Scene::default();
    for (i, &slot) in slots.iter().enumerate() {
        let at = rect(10.0 * i as f32, 0.0, 8.0, 8.0);
        scene.push_picture(picture(at, rect(0.0, 0.0, 8.0, 8.0), slot));
    }
    scene
}

fn texture_of(renderer: &Renderer, slot: u32) -> Option<Texture> {
    let texture = renderer.core.pictures.texture(TextureSlot::new(slot))?;
    Some(objc2::Message::retain(texture))
}

fn waiting(released: &Released) -> usize {
    released.all().count()
}

fn is_zeroed(renderer: &mut Renderer, texture: &Texture) -> bool {
    let bytes = renderer.read_texture(texture).expect("it reads back");
    bytes.iter().all(|byte| *byte == 0)
}

fn kinds(warnings: &[crate::backend::Warning]) -> Vec<&'static str> {
    warnings.iter().map(|warning| warning.kind).collect()
}

fn indices(slots: SlotSet) -> Vec<u32> {
    slots.iter().map(TextureSlot::index).collect()
}

#[test]
fn metal_draws_a_picture_as_the_reference_does() {
    let whole = rect(0.0, 0.0, 16.0, 12.0);
    let mut scene = Scene::default();
    scene.push_quad(quad(0.0, 0.0, 96.0, 40.0, Rgba(200, 40, 90, 255)));
    // At its own size, stretched, shrunk, cropped, and at a fraction of a pixel.
    scene.push_picture(picture(rect(4.0, 4.0, 16.0, 12.0), whole, 3));
    scene.push_picture(picture(rect(24.0, 4.0, 40.0, 30.0), whole, 3));
    scene.push_picture(picture(rect(68.0, 4.0, 9.0, 7.0), whole, 3));
    scene.push_picture(picture(
        rect(68.25, 16.25, 20.5, 15.5),
        rect(5.0, 3.0, 8.0, 6.0),
        3,
    ));
    // Texels that fade out, from a slot of another size.
    let faded = rect(0.0, 0.0, 8.0, 8.0);
    scene.push_picture(picture(rect(4.0, 24.0, 16.0, 16.0), faded, 70));
    // Rounded corners with half opacity, a clip, then the scene's darken.
    scene.push_picture(Picture {
        radii: [9.0, 3.0, 0.0, 6.0],
        opacity: 128,
        ..picture(rect(4.0, 48.0, 32.0, 24.0), whole, 3)
    });
    scene.push_clip(rect(44.25, 50.25, 20.5, 14.5));
    scene.push_picture(Picture {
        radii: [8.0; 4],
        ..picture(rect(40.0, 48.0, 32.0, 24.0), whole, 3)
    });
    scene.pop_clip();
    scene.set_darken(0.4);
    scene.push_picture(picture(rect(76.0, 48.0, 16.0, 16.0), faded, 70));
    scene.set_darken(0.0);
    // A quad starts a layer, with a picture over it.
    scene.push_quad(quad(10.0, 54.0, 12.0, 12.0, Rgba(20, 220, 80, 180)));
    scene.push_picture(picture(rect(14.0, 58.0, 8.0, 8.0), faded, 70));
    let uploads = vec![
        create_of(3, [16, 12], texels(16, 12, |_| 255)),
        create_of(70, [8, 8], texels(8, 8, |x| (x * 36) as u8)),
    ];
    assert_within_metal_bound("pictures", &scene, uploads, CLEAR, surface(96));
}

#[test]
fn pictures_of_edge_sizes_match_the_reference() {
    let texture = |slot, w, h| create_of(slot, [w, h], texels(w, h, |_| 255));
    let mut scene = Scene::default();
    let whole = |w: f32, h: f32| rect(0.0, 0.0, w, h);
    scene.push_picture(picture(rect(4.0, 4.0, 1.0, 1.0), whole(1.0, 1.0), 0));
    scene.push_picture(picture(rect(8.0, 4.0, 20.0, 12.0), whole(1.0, 1.0), 0));
    scene.push_picture(picture(rect(32.0, 4.0, 3.0, 5.0), whole(3.0, 5.0), 1));
    scene.push_picture(picture(rect(40.0, 4.0, 15.0, 25.0), whole(3.0, 5.0), 1));
    let side = MAX_PICTURE_SIDE_PX;
    let [wide, tall] = [whole(side as f32, 1.0), whole(1.0, side as f32)];
    scene.push_picture(picture(rect(0.0, 36.0, 64.0, 8.0), wide, 2));
    // The last 64 texels, up to the texture's far edge.
    let end = rect(side as f32 - 64.0, 0.0, 64.0, 1.0);
    scene.push_picture(picture(rect(0.0, 48.0, 64.0, 1.0), end, 2));
    scene.push_picture(picture(rect(58.0, 0.0, 4.0, 34.0), tall, 3));
    let uploads = vec![
        texture(0, 1, 1),
        texture(1, 3, 5),
        texture(2, side, 1),
        texture(3, 1, side),
    ];
    assert_within_metal_bound("edge sizes", &scene, uploads, CLEAR, surface(64));
}

#[test]
fn an_opaque_picture_draws_its_own_texels() {
    // The comparison with the reference would pass if neither drew.
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let mut scene = Scene::default();
    scene.push_picture(picture(
        rect(3.0, 4.0, 16.0, 12.0),
        rect(0.0, 0.0, 16.0, 12.0),
        127,
    ));
    let bytes = texels(16, 12, |_| 255);
    let uploads = vec![create_of(127, [16, 12], bytes.clone())];
    let image = draw_image(&mut renderer, &scene, uploads, CLEAR);
    let differing = (0..16 * 12)
        .filter(|&at| {
            let texel = &bytes[at * 4..at * 4 + 4];
            image.pixel(3 + at as u32 % 16, 4 + at as u32 / 16) != *texel
        })
        .count();
    assert_eq!(differing, 0, "pixels that are not their texel");
    assert!(image.pixel(2, 4) == [30, 60, 90, 255], "outside: the clear");
    assert!(renderer.take_warnings().is_empty());
}

#[test]
fn metal_clears_a_released_texture() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let scene = pictures_of(&[5, 6]);
    draw_image(
        &mut renderer,
        &scene,
        vec![create(5, 8), create(6, 8)],
        CLEAR,
    );
    let [released, kept] = [5, 6].map(|slot| texture_of(&renderer, slot).expect("a texture"));
    assert!(!is_zeroed(&mut renderer, &released), "it holds the picture");
    draw_image(
        &mut renderer,
        &pictures_of(&[6]),
        vec![release_picture(5)],
        CLEAR,
    );
    assert!(is_zeroed(&mut renderer, &released), "cleared by its frame");
    assert!(texture_of(&renderer, 5).is_none(), "the slot is empty");
    assert!(!is_zeroed(&mut renderer, &kept), "the other slot is kept");
    // The texture is freed at the slot's next use.
    assert_eq!(waiting(&renderer.core.released), 1);
    for left in [1, 0] {
        draw_image(&mut renderer, &pictures_of(&[6]), Vec::new(), CLEAR);
        assert_eq!(waiting(&renderer.core.released), left);
    }
    assert!(renderer.take_warnings().is_empty());
}

#[test]
fn a_slot_reused_in_one_frame_draws_the_new_picture() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let scene = pictures_of(&[0]);
    draw_image(&mut renderer, &scene, vec![create(0, 8)], CLEAR);
    let old = texture_of(&renderer, 0).expect("a texture");
    let green = [0, 255, 0, 255].repeat(64);
    let uploads = vec![release_picture(0), create_of(0, [8, 8], green)];
    let image = draw_image(&mut renderer, &scene, uploads, CLEAR);
    assert!(image.pixel(4, 4) == [0, 255, 0, 255], "the new picture");
    assert!(is_zeroed(&mut renderer, &old));
}

#[test]
fn metal_wipes_picture_staging() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let scene = pictures_of(&[0, 1]);
    let uploads = vec![create(0, 8), create_of(1, [3, 1], texels(3, 1, |_| 255))];
    draw_image(&mut renderer, &scene, uploads, CLEAR);
    draw_image(&mut renderer, &scene, Vec::new(), CLEAR);
    let wiped = wiped_by(|| {
        renderer.draw(&scene, Vec::new(), CLEAR).expect("a frame");
    });
    assert_eq!(wiped, 8 * 8 * 4 + 3 * 4, "every staged picture byte");
}

fn backend(size: Size, config: &RendererConfig) -> Option<(Retained<CAMetalLayer>, MetalBackend)> {
    backend_over(size, size, config)
}

fn packet(scene: Scene, uploads: Vec<TextureUpload>) -> FramePacket {
    FramePacket {
        scene,
        uploads,
        clear: CLEAR,
    }
}

fn failed_by(backend: &mut MetalBackend, slots: &[u32], uploads: Vec<TextureUpload>) -> Vec<u32> {
    let stats = backend.draw(packet(pictures_of(slots), uploads));
    indices(stats.expect("the frame draws").failed_pictures)
}

#[test]
fn metal_refuses_the_picture_stages() {
    let config =
        RendererConfig::new().with_stage(RendererStage::PictureSrgbTexture, StageChoice::On);
    let Some((_layer, mut backend)) = backend(surface(64), &config) else {
        return;
    };
    assert!(failed_by(&mut backend, &[0], vec![create(0, 8)]).is_empty());
    assert_eq!(kinds(&backend.take_warnings()), [WARN_STAGE_NEEDS]);
    let texture = backend.core().pictures.texture(TextureSlot::new(0));
    let format = texture.expect("a texture").pixelFormat();
    assert_eq!(format, MTLPixelFormat::RGBA8Unorm);
}

#[test]
fn a_refused_texture_fails_its_slot() {
    let Some((_layer, mut backend)) = backend(surface(64), &RendererConfig::new()) else {
        return;
    };
    assert!(failed_by(&mut backend, &[1], vec![create(1, 8)]).is_empty());
    backend.core().pictures.refuse_creates = true;
    assert_eq!(failed_by(&mut backend, &[1, 2], vec![create(2, 8)]), [2]);
    let warnings = kinds(&backend.take_warnings());
    assert_eq!(warnings, [WARN_PICTURE_CREATE_FAILED, WARN_PICTURE_MISSING]);
    assert!(failed_by(&mut backend, &[1], Vec::new()).is_empty());
    // The core sends the picture again into the same slot, with no release.
    backend.core().pictures.refuse_creates = false;
    assert!(failed_by(&mut backend, &[1, 2], vec![create(2, 8)]).is_empty());
    assert_eq!(indices(backend.core().pictures.held()), [1, 2]);
}

#[test]
fn a_bad_step_or_an_empty_slot_is_reported() {
    let Some((_layer, mut backend)) = backend(surface(64), &RendererConfig::new()) else {
        return;
    };
    // Pixels of the wrong length are refused by the plan.
    let short = create_of(4, [8, 8], vec![9; 8]);
    assert_eq!(failed_by(&mut backend, &[], vec![short]), [4]);
    assert_eq!(
        kinds(&backend.take_warnings()),
        [WARN_PICTURE_UPLOAD_INVALID]
    );
    // A slot that no create filled is reported, so that the app does not show a hole for good.
    assert_eq!(failed_by(&mut backend, &[9], Vec::new()), [9]);
    assert_eq!(kinds(&backend.take_warnings()), [WARN_PICTURE_MISSING]);
}

fn held_textures(backend: &mut MetalBackend, slots: &[u32]) -> Vec<Texture> {
    let pictures = &backend.core().pictures;
    let texture = |&slot| {
        pictures
            .texture(TextureSlot::new(slot))
            .map(objc2::Message::retain)
    };
    slots.iter().filter_map(texture).collect()
}

/// How many of `textures` hold a byte that is not zero.
fn with_pixels(textures: &[Texture]) -> usize {
    let mut reader = Renderer::new(surface(8)).expect("a reader");
    let kept = textures.iter().filter(|t| !is_zeroed(&mut reader, t));
    kept.count()
}

fn purge_of(slots: &[u32], keep_last: bool) -> Purge {
    Purge {
        uploads: slots.iter().copied().map(release_picture).collect(),
        presents: 0,
        keep_last,
        off_screen: false,
    }
}

#[test]
fn a_purge_frees_with_no_frame_to_come() {
    let Some((_layer, mut backend)) = backend(surface(64), &RendererConfig::new()) else {
        return;
    };
    let uploads = vec![create(0, 8), create(1, 8), create(2, 8)];
    assert!(failed_by(&mut backend, &[0, 1, 2], uploads).is_empty());
    let textures = held_textures(&mut backend, &[0, 1, 2]);
    assert_eq!(with_pixels(&textures), 3);
    // With no area nothing is drawn, so the purge alone clears and frees.
    backend.resize(Size { w: 0, h: 0 }).expect("resized");
    let before = backend.presented_frames();
    backend.purge(purge_of(&[0, 2], false)).expect("purged");
    assert_eq!(backend.presented_frames(), before);
    assert_eq!(indices(backend.core().pictures.held()), [1]);
    assert_eq!(waiting(&backend.core().released), 0);
    assert_eq!(with_pixels(&textures), 1, "the slot not released is kept");
    // The slots are free for new pictures.
    backend.resize(surface(64)).expect("resized");
    assert!(failed_by(&mut backend, &[0, 1], vec![create(0, 8)]).is_empty());
    assert!(backend.take_warnings().is_empty());
}

#[test]
fn the_background_present_fails_no_slot() {
    let Some((_layer, mut backend)) = backend(surface(64), &RendererConfig::new()) else {
        return;
    };
    assert!(failed_by(&mut backend, &[0, 1], vec![create(0, 8), create(1, 8)]).is_empty());
    let textures = held_textures(&mut backend, &[0, 1]);
    let before = backend.presented_frames();
    backend.purge(purge_of(&[0, 1], true)).expect("purged");
    assert_eq!(backend.presented_frames(), before + 1);
    assert!(backend.take_warnings().is_empty());
    assert!(backend.core().pictures.held().is_empty());
    assert_eq!(waiting(&backend.core().released), 0, "none waits at rest");
    assert_eq!(with_pixels(&textures), 0);
    assert!(failed_by(&mut backend, &[], Vec::new()).is_empty());
}

/// A purge that releases slot 0, on a backend with pictures in slots 0 and 1, whose clear is read
/// as ending in `state`. Returns the textures and the purge's error.
fn purged_badly(state: BufferState) -> Option<(MetalBackend, Vec<Texture>, RenderError)> {
    let (_layer, mut backend) = backend(surface(64), &RendererConfig::new())?;
    assert!(failed_by(&mut backend, &[0, 1], vec![create(0, 8), create(1, 8)]).is_empty());
    let textures = held_textures(&mut backend, &[0, 1]);
    backend.resize(Size { w: 0, h: 0 }).expect("resized");
    backend.core().wait_all_slots().expect("the frame ends");
    // The frame's own buffer is done, so only the purge's clear can fail.
    backend.core().slots = Default::default();
    let error = with_short_waits(|| {
        with_told_state(state, || {
            backend.purge(purge_of(&[0], false)).expect_err("told")
        })
    });
    assert_eq!(indices(backend.core().pictures.held()), [0, 1]);
    assert_eq!(backend.core().flow.pending_mut().len(), 1, "still queued");
    Some((backend, textures, error))
}

#[test]
fn a_refused_purge_clear_frees_nothing() {
    let Some((backend, _, error)) = purged_badly(BufferState::Failed(NOT_PERMITTED)) else {
        return;
    };
    assert!(matches!(error, RenderError::SurfaceLost));
    drop(backend);
    assert_eq!(
        owed::waiting(),
        (0, 0),
        "the GPU works again: the drop clears"
    );
}

#[test]
fn a_purge_clear_still_open_frees_nothing() {
    let Some((mut backend, textures, error)) = purged_badly(BufferState::Pending) else {
        return;
    };
    assert!(matches!(error, RenderError::Device(METAL_WAIT_TIMED_OUT)));
    assert_eq!(backend.core().unended.len(), 1, "its buffer is kept");
    backend.purge(purge_of(&[], false)).expect("purged");
    assert_eq!(indices(backend.core().pictures.held()), [1]);
    assert_eq!(with_pixels(&textures), 1);
}

#[test]
fn a_released_picture_outlives_an_open_status() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let scene = pictures_of(&[0]);
    draw_image(&mut renderer, &scene, vec![create(0, 8)], CLEAR);
    draw_image(&mut renderer, &scene, vec![release_picture(0)], CLEAR);
    draw_image(&mut renderer, &scene, Vec::new(), CLEAR);
    // At the slot's next use the event has signalled and the status is read as open.
    let committed = renderer.committed_frames();
    with_short_waits(|| {
        with_told_state(BufferState::Pending, || {
            renderer
                .draw(&scene, Vec::new(), CLEAR)
                .expect("a late slot")
        })
    });
    assert_eq!(renderer.committed_frames(), committed, "the frame waits");
    assert_eq!(waiting(&renderer.core.released), 1, "and the texture stays");
    draw_image(&mut renderer, &scene, Vec::new(), CLEAR);
    assert_eq!(waiting(&renderer.core.released), 0);
}

#[test]
fn a_release_under_glass_clears_and_draws() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    let mut scene = Scene::default();
    scene.push_quad(quad(0.0, 0.0, 64.0, 40.0, Rgba(200, 40, 40, 255)));
    scene.push_glass(glass_at(rect(8.0, 8.0, 40.0, 24.0)));
    scene.push_picture(picture(
        rect(4.0, 48.0, 8.0, 8.0),
        rect(0.0, 0.0, 8.0, 8.0),
        0,
    ));
    draw_image(&mut renderer, &scene, vec![create(0, 8)], CLEAR);
    let old = texture_of(&renderer, 0).expect("a texture");
    // The atlas step has the backdrop blurred again, so the uploads go into the glass pass's
    // buffer.
    let green = create_of(0, [8, 8], [0, 255, 0, 255].repeat(64));
    let mut uploads = atlas_uploads();
    uploads.extend([release_picture(0), green]);
    let image = draw_image(&mut renderer, &scene, uploads, CLEAR);
    let slot = renderer.core.last.expect("a frame");
    assert!(renderer.core.slots[slot].glass.is_some(), "it blurs");
    assert!(is_zeroed(&mut renderer, &old));
    assert!(image.pixel(8, 52) == [0, 255, 0, 255], "the new picture");
}

#[test]
fn a_purge_keeps_a_failure_for_the_next_frame() {
    let Some((_layer, mut backend)) = backend(surface(64), &RendererConfig::new()) else {
        return;
    };
    assert!(failed_by(&mut backend, &[], Vec::new()).is_empty());
    backend.core().pictures.refuse_creates = true;
    let purge = Purge {
        uploads: vec![create(3, 8)],
        presents: 1,
        keep_last: true,
        off_screen: false,
    };
    backend.purge(purge).expect("purged");
    assert_eq!(failed_by(&mut backend, &[], Vec::new()), [3]);
}

#[test]
fn drop_clears_held_and_released_pictures() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let scene = pictures_of(&[0, 1]);
    draw_image(
        &mut renderer,
        &scene,
        vec![create(0, 8), create(1, 8)],
        CLEAR,
    );
    let textures = [0, 1].map(|slot| texture_of(&renderer, slot).expect("a texture"));
    assert_eq!(with_pixels(&textures), 2);
    drop(renderer);
    assert_eq!(with_pixels(&textures), 0);
}

#[test]
fn a_failed_drop_wait_keeps_pictures() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(32))) else {
        return;
    };
    let scene = pictures_of(&[0, 1]);
    draw_image(
        &mut renderer,
        &scene,
        vec![create(0, 8), create(1, 8)],
        CLEAR,
    );
    draw_image(&mut renderer, &scene, vec![release_picture(0)], CLEAR);
    renderer.drop_after_failed_wait();
    let kept = "the target, the held picture and the released one";
    assert_eq!(owed::waiting().0, 3, "{kept}");
}

#[test]
fn released_lists_stay_within_their_room() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(8))) else {
        return;
    };
    let every = |step: fn(u32) -> TextureUpload| (0..MAX_PICTURE_TEXTURES).map(step);
    let scene = Scene::default();
    let fill = every(|slot| create(slot, 1)).collect();
    renderer.draw(&scene, fill, CLEAR).expect("a frame");
    for frame in 1..=4 {
        let steps = every(release_picture).chain(every(|slot| create(slot, 1)));
        renderer
            .draw(&scene, steps.collect(), CLEAR)
            .expect("a frame");
        let bound = FRAMES_IN_FLIGHT.min(frame) * MAX_PICTURE_TEXTURES;
        assert_eq!(waiting(&renderer.core.released), bound as usize);
    }
    assert!(renderer.take_warnings().is_empty());
}

#[test]
fn a_picture_upload_keeps_the_glass_blur() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    let mut scene = Scene::default();
    scene.push_quad(quad(0.0, 0.0, 64.0, 40.0, Rgba(200, 40, 40, 255)));
    scene.push_glass(glass_at(rect(8.0, 8.0, 40.0, 24.0)));
    scene.push_picture(picture(
        rect(4.0, 48.0, 8.0, 8.0),
        rect(0.0, 0.0, 8.0, 8.0),
        0,
    ));
    let blurs = |renderer: &Renderer| {
        let slot = renderer.core.last.expect("a frame");
        renderer.core.slots[slot].glass.is_some()
    };
    draw_image(&mut renderer, &scene, vec![create(0, 8)], CLEAR);
    assert!(blurs(&renderer), "the first frame blurs");
    // A new picture blurs only what it is under. An atlas step blurs everything.
    let arrival = vec![release_picture(0), create(0, 8)];
    draw_image(&mut renderer, &scene, arrival, CLEAR);
    assert!(
        !blurs(&renderer),
        "a picture's upload is no change under glass"
    );
    draw_image(&mut renderer, &scene, atlas_uploads(), CLEAR);
    assert!(blurs(&renderer));
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "objc2's debug-build message checks allocate on Metal calls with a struct argument; run with --release"
)]
fn metal_a_steady_frame_allocates_nothing_with_pictures() {
    let Some(mut renderer) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    renderer.core.set_report(true);
    let mut scene = every_kind_scene();
    for picture in pictures_of(&[0, 1, 0, 2]).pictures {
        scene.push_picture(picture.item);
    }
    let mut uploads = atlas_uploads();
    uploads.extend([create(0, 8), create(1, 8), create(2, 8)]);
    renderer.draw(&scene, uploads, CLEAR).expect("a frame");
    for _ in 0..2 {
        renderer.draw(&scene, Vec::new(), CLEAR).expect("a frame");
    }
    let ops = heap_ops(|| {
        renderer.draw(&scene, Vec::new(), CLEAR).expect("a frame");
        assert!(renderer.frame_report(Some(&scene)).is_some());
    });
    assert_eq!(ops, 0);
    assert_eq!(renderer.core.pictures.held().iter().count(), 3);
}
