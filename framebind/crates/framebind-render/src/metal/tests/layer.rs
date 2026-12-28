//! `MetalBackend` over a `CAMetalLayer` in no window. Such a layer hands out drawables at once, so
//! a late one is tested in `flow/tests.rs`.

use std::ffi::c_void;

use objc2::encode::{Encode, Encoding, RefEncode};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2_metal::MTLPixelFormat;
use objc2_quartz_core::CAMetalLayer;

use super::super::Renderer;
use super::super::backend::MetalBackend;
use super::super::layer::dropped_by;
use super::super::{MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED};
use super::wipe::staged_bytes;
use super::{CLEAR, atlas_uploads, cost_with_glass, every_kind_scene, metal_or_skip, surface};
use crate::alloc_count::heap_ops;
use crate::backend::{
    Backend, FramePacket, Purge, RenderBackend, RenderError, TextureUpload, wiped_by,
};
use crate::frame::RING_BYTES;
use crate::geometry::Size;
use crate::glass::session::{GLASS_BUDGET_FRAMES, ToldTimes, WARN_GLASS_BUDGET};
use crate::purge::PurgeOps;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::warnings::WARN_STAGE_NEEDS;

/// `CGSize`, which the bindings have only with a crate the backend does not use.
#[repr(C)]
#[derive(Clone, Copy)]
struct DrawableSize {
    width: f64,
    height: f64,
}

// SAFETY: two doubles, as `CGSize` is.
unsafe impl Encode for DrawableSize {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[Encoding::Double, Encoding::Double]);
}

// SAFETY: as above.
unsafe impl RefEncode for DrawableSize {
    const ENCODING_REF: Encoding = Encoding::Pointer(&<Self as Encode>::ENCODING);
}

/// The view does this on the main thread before it calls `resize`.
fn set_drawable_size(layer: &CAMetalLayer, size: Size) {
    let size = DrawableSize {
        width: f64::from(size.w),
        height: f64::from(size.h),
    };
    // SAFETY: `setDrawableSize:` takes one `CGSize` and returns nothing.
    unsafe { msg_send![layer, setDrawableSize: size] }
}

pub(super) fn backend_over(
    drawable: Size,
    wanted: Size,
    config: &RendererConfig,
) -> Option<(Retained<CAMetalLayer>, MetalBackend)> {
    let layer = CAMetalLayer::new();
    set_drawable_size(&layer, drawable);
    let pointer = Retained::as_ptr(&layer).cast_mut().cast::<c_void>();
    // SAFETY: `layer` holds the object for the call. The main thread matters only for a layer in a
    // view, and nothing else touches this one.
    let backend = metal_or_skip(|| unsafe { MetalBackend::open(pointer, wanted, config) })?;
    Some((layer, backend))
}

fn packet(uploads: Vec<TextureUpload>) -> FramePacket {
    FramePacket {
        scene: every_kind_scene(),
        uploads,
        clear: CLEAR,
    }
}

#[test]
fn the_first_layer_draw_presents() {
    let size = surface(64);
    let Some((_layer, mut backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    backend
        .draw(packet(atlas_uploads()))
        .expect("the frame draws");
    assert_eq!(backend.presented_frames(), 1);
    assert!(backend.take_warnings().is_empty());
    assert!(!backend.stale());
    assert!(backend.gpu_family() <= 10);
    #[cfg(target_arch = "aarch64")]
    assert!(backend.gpu_family() >= 1);
}

#[test]
fn the_layer_backend_reports_only_when_asked() {
    let size = surface(64);
    let Some((_layer, mut off)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    off.draw(packet(atlas_uploads())).expect("frame");
    assert!(off.frame_report().is_none());
    let asked = RendererConfig::new().with_frame_report(true);
    let Some((_layer, mut on)) = backend_over(size, size, &asked) else {
        return;
    };
    assert!(on.frame_report().is_some_and(|r| r.cost.instances == 0));
    on.draw(packet(atlas_uploads())).expect("frame");
    let report = on.frame_report().expect("asked for");
    assert!(report.render_ns > 0);
    assert_eq!(report.cost, cost_with_glass(&every_kind_scene(), size));
}

#[test]
fn the_layer_is_set_up() {
    let size = surface(64);
    let Some((layer, _backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    assert_eq!(layer.pixelFormat(), MTLPixelFormat::BGRA8Unorm_sRGB);
    assert!(layer.framebufferOnly());
    assert_eq!(layer.maximumDrawableCount(), 2);
    assert!(layer.allowsNextDrawableTimeout());
    assert!(!layer.presentsWithTransaction());
    assert!(layer.device().is_some());
}

#[test]
fn a_changed_drawable_size_marks_stale() {
    let wanted = surface(64);
    let Some((layer, mut backend)) =
        backend_over(Size { w: 48, h: 64 }, wanted, &RendererConfig::new())
    else {
        return;
    };
    backend
        .draw(packet(atlas_uploads()))
        .expect("the frame draws");
    assert_eq!(
        backend.presented_frames(),
        1,
        "a stale drawable still presents"
    );
    assert!(backend.stale());
    // The redraw at the wanted size clears it.
    set_drawable_size(&layer, wanted);
    backend.redraw().expect("the redraw draws");
    assert_eq!(backend.presented_frames(), 2);
    assert!(!backend.stale());
    backend.redraw().expect("nothing to redraw");
    assert_eq!(backend.presented_frames(), 2);
}

#[test]
fn a_resize_changes_what_is_wanted() {
    let Some((layer, mut backend)) = backend_over(surface(64), surface(64), &RendererConfig::new())
    else {
        return;
    };
    backend
        .draw(packet(atlas_uploads()))
        .expect("the frame draws");
    assert!(!backend.stale());
    // The backend's size differs from the layer's.
    backend
        .resize(Size { w: 32, h: 32 })
        .expect("a usable size");
    backend.draw(packet(Vec::new())).expect("the frame draws");
    assert!(backend.stale(), "the drawable is still 64 by 64");
    set_drawable_size(&layer, Size { w: 32, h: 32 });
    backend.redraw().expect("the redraw draws");
    assert!(!backend.stale());
    backend
        .resize(Size { w: 0, h: 32 })
        .expect("a size without area");
    let before = backend.presented_frames();
    backend.draw(packet(Vec::new())).expect("skipped");
    assert_eq!(backend.presented_frames(), before);
    assert!(!backend.stale());
}

#[test]
fn an_oversized_surface_is_refused() {
    let too_big = Size {
        w: MAX_TEXTURE_SIDE_PX + 1,
        h: 1,
    };
    let layer = CAMetalLayer::new();
    let pointer = Retained::as_ptr(&layer).cast_mut().cast::<c_void>();
    let config = RendererConfig::new();
    // SAFETY: `layer` holds the object for the call.
    let refused = unsafe { MetalBackend::open(pointer, too_big, &config) };
    assert!(matches!(
        refused,
        Err(RenderError::Device(METAL_ALLOCATION_FAILED))
    ));
    let Some((_layer, mut backend)) = backend_over(surface(64), surface(64), &config) else {
        return;
    };
    assert!(matches!(
        backend.resize(too_big),
        Err(RenderError::Device(METAL_ALLOCATION_FAILED))
    ));
    backend
        .draw(packet(Vec::new()))
        .expect("the old size stands");
    assert!(!backend.stale());
}

#[test]
fn a_stage_choice_metal_lacks_is_one_warning() {
    let size = surface(64);
    let config = RendererConfig::new()
        .with_stage(RendererStage::OpaquePath, StageChoice::On)
        .with_stage(RendererStage::PartialRedraw, StageChoice::On);
    let Some((_layer, mut backend)) = backend_over(size, size, &config) else {
        return;
    };
    backend
        .draw(packet(atlas_uploads()))
        .expect("the frame draws");
    let warnings = backend.take_warnings();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].kind, WARN_STAGE_NEEDS);
    assert_eq!(warnings[0].count, 1);
    backend.draw(packet(Vec::new())).expect("the frame draws");
    assert!(backend.take_warnings().is_empty(), "counted once");
}

#[test]
fn purge_presents_and_wipes() {
    let size = surface(64);
    let Some((_layer, mut backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    let uploads = atlas_uploads();
    let staged = staged_bytes(&uploads);
    assert!(staged > 0);
    backend.draw(packet(uploads)).expect("the frame draws");
    let purge = Purge {
        uploads: vec![TextureUpload::Clear, TextureUpload::ColorClear],
        presents: 5,
        keep_last: false,
        off_screen: false,
    };
    let wiped = wiped_by(|| backend.purge(purge).expect("the purge runs"));
    // The whole ring, and the one staging slot with the upload.
    assert_eq!(wiped as u64, RING_BYTES + staged);
    // Asked for 5, but one of the layer's two drawables shows the scene already.
    assert_eq!(backend.presented_frames(), 2);
    assert!(!backend.stale());
    assert!(backend.take_spare_scene().is_none());
    backend.redraw().expect("nothing kept");
    assert_eq!(backend.presented_frames(), 2);
}

#[test]
fn purge_wipes_glass_targets() {
    let size = surface(64);
    let Some((_layer, mut backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    let Some(mut reader) = metal_or_skip(|| Renderer::new(size)) else {
        return;
    };
    let mut holds_pixels = |texture: &_| {
        let bytes = reader.read_texture(texture).expect("the texture reads");
        bytes.iter().any(|byte| *byte != 0)
    };
    backend
        .draw(packet(atlas_uploads()))
        .expect("the frame draws");
    // Presenting the kept scene draws over a new target.
    for presents in [1, 0] {
        // The reader's command queue does not wait for this one's frame.
        backend.wait_idle().expect("the frame ends");
        let targets = backend.glass_textures();
        assert!(holds_pixels(&targets[0]), "a blurred backdrop");
        let purge = Purge {
            uploads: Vec::new(),
            presents,
            keep_last: true,
            off_screen: false,
        };
        backend.purge(purge).expect("the purge runs");
        for (i, texture) in targets.iter().enumerate() {
            assert!(!holds_pixels(texture), "texture {i} holds pixels");
        }
        assert!(backend.glass_textures().is_empty(), "no target is left");
        backend.draw(packet(Vec::new())).expect("the frame draws");
    }
}

#[test]
fn the_layer_backend_keeps_to_the_budget() {
    let size = surface(64);
    let Some((_layer, mut backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    backend.draw(packet(atlas_uploads())).expect("first frame");
    assert!(!backend.glass_textures().is_empty(), "glass at first");
    backend.core().timing.told_glass = Some(ToldTimes::steady(u64::MAX));
    for _ in 0..GLASS_BUDGET_FRAMES + 2 {
        backend.core().glass.forget_backdrops();
        backend.draw(packet(Vec::new())).expect("a frame");
    }
    assert!(backend.glass_textures().is_empty(), "the glass went");
    let kinds: Vec<_> = backend.flush_warnings().iter().map(|w| w.kind).collect();
    assert_eq!(kinds, [WARN_GLASS_BUDGET]);
    // The host drops a lost backend and makes another in the same session.
    let Some((_layer, mut next)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    next.draw(packet(atlas_uploads())).expect("a frame");
    assert!(next.glass_textures().is_empty(), "no glass comes back");
    assert!(next.flush_warnings().is_empty(), "noted once a session");
}

#[test]
fn a_purge_keeps_the_last_scene_on_request() {
    let size = surface(64);
    let Some((layer, mut backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    backend.draw(packet(Vec::new())).expect("the frame draws");
    let purge = Purge {
        keep_last: true,
        ..Default::default()
    };
    backend.purge(purge).expect("the purge runs");
    assert_eq!(
        backend.presented_frames(),
        1,
        "nothing asked, nothing waits"
    );
    set_drawable_size(&layer, Size { w: 32, h: 32 });
    backend.draw(packet(Vec::new())).expect("the frame draws");
    assert!(backend.stale());
}

/// In a debug build objc2's message checks allocate on every call that takes a struct, so this
/// needs `--release`.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "objc2's debug-build message checks allocate on Metal calls with a struct argument; run with --release"
)]
fn a_steady_layer_frame_allocates_nothing() {
    let size = surface(64);
    let Some((_layer, mut backend)) = backend_over(size, size, &RendererConfig::new()) else {
        return;
    };
    backend.draw(packet(atlas_uploads())).expect("first frame");
    // The render thread builds the next frame in the scene a draw lets go of.
    let mut spare = None;
    for _ in 0..3 {
        let next = packet(Vec::new());
        backend.draw(next).expect("warm-up frame");
        spare = backend.take_spare_scene();
    }
    assert!(spare.is_some());
    let steady = packet(Vec::new());
    let ops = heap_ops(|| {
        backend.draw(steady).expect("steady frame");
    });
    assert_eq!(ops, 0);
}

#[test]
fn a_busy_drop_does_not_leak_the_layer() {
    let size = surface(64);
    // The running frames do not use the layer object, so it goes after a failed wait too.
    for busy in [false, true] {
        let Some((_layer, backend)) = backend_over(size, size, &RendererConfig::new()) else {
            return;
        };
        let dropped = dropped_by(|| {
            if busy {
                backend.drop_after_failed_wait();
            } else {
                drop(backend);
            }
        });
        assert_eq!(dropped, 1, "busy: {busy}");
    }
}
