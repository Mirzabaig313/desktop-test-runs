//! `MetalBackend` without a window: the BGRA pipelines, the byte order of a layer frame, `Send`,
//! the objects `new` refuses, the stage choices, and the device error text.

use std::ffi::c_void;

use objc2::rc::{Retained, Weak, autoreleasepool};
use objc2::runtime::NSObject;
use objc2_metal::{MTLCommandBufferError, MTLPixelFormat};
use objc2_quartz_core::CALayer;

use super::super::Renderer;
use super::super::backend::MetalBackend;
use super::super::device::{Gpu, SharedBuffer};
use super::super::flow::NOT_PERMITTED;
use super::super::pipelines::Pipelines;
use super::super::render_core::RenderCore;
use super::super::target::Offscreen;
use super::{CLEAR, atlas_uploads, draw_image, every_kind_scene, metal_or_skip, surface, with_gpu};
use crate::backend::{RenderBackend, RenderError};
use crate::frame::RING_BYTES;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};

const BGRA: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm_sRGB;

#[test]
fn bgra_pipelines_build_for_the_layer() {
    with_gpu(|gpu| {
        assert!(Pipelines::new(&gpu.device, BGRA).is_ok());
    });
}

/// A renderer whose target is BGRA, as a layer's drawables are.
fn bgra_renderer(side: u32) -> Result<Renderer, RenderError> {
    let gpu = Gpu::new()?;
    let pipelines = Pipelines::new(&gpu.device, BGRA)?;
    let output = Offscreen::with_format(&gpu.device, surface(side), BGRA)?;
    let ring = SharedBuffer::new(&gpu.device, RING_BYTES)?;
    Ok(Renderer::assemble(
        RenderCore::new(gpu, pipelines, ring),
        output,
    ))
}

#[test]
fn bgra_frame_swaps_red_and_blue() {
    let Some(mut rgba) = metal_or_skip(|| Renderer::new(surface(64))) else {
        return;
    };
    let Some(mut bgra) = metal_or_skip(|| bgra_renderer(64)) else {
        return;
    };
    let scene = every_kind_scene();
    let expected = draw_image(&mut rgba, &scene, atlas_uploads(), CLEAR);
    let drawn = draw_image(&mut bgra, &scene, atlas_uploads(), CLEAR);
    let mut swapped = expected.pixels.clone();
    for pixel in swapped.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    assert_eq!(
        (drawn.width, drawn.height),
        (expected.width, expected.height)
    );
    assert!(drawn.pixels == swapped, "bytes 0 and 2 are swapped");
    assert!(
        drawn.pixels != expected.pixels,
        "the scene has red and blue"
    );
}

#[test]
fn metal_backend_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<MetalBackend>();
    fn assert_render_backend<T: RenderBackend>() {}
    assert_render_backend::<MetalBackend>();
}

fn open(layer: *mut c_void) -> Result<MetalBackend, RenderError> {
    // SAFETY: `layer` is null or a live object for the call, and the tests that make an object
    // keep it alive until `open` returns; no test needs the main thread, since the object is
    // refused before any layer property is touched.
    unsafe { MetalBackend::open(layer, surface(64), &RendererConfig::new()) }
}

#[test]
fn a_null_layer_is_surface_lost() {
    assert!(matches!(
        open(std::ptr::null_mut()),
        Err(RenderError::SurfaceLost)
    ));
}

/// Makes an object, offers it to `open` (it must be refused), drops the error and the object's
/// own reference, and checks a weak reference to it is gone after the pool: `open` kept no
/// reference.
fn refused_and_not_kept<T: objc2::Message + 'static>(make: impl FnOnce() -> Retained<T>) {
    let weak = autoreleasepool(|_| {
        let object = make();
        let weak = Weak::from_retained(&object);
        let pointer = Retained::as_ptr(&object).cast_mut().cast::<c_void>();
        let refused = open(pointer);
        assert!(matches!(refused, Err(RenderError::SurfaceLost)));
        drop(refused);
        drop(object);
        weak
    });
    assert!(weak.load().is_none(), "the refused object was retained");
}

#[test]
fn a_non_layer_object_is_surface_lost() {
    refused_and_not_kept(NSObject::new);
    refused_and_not_kept(CALayer::new);
}

#[test]
fn device_text_names_the_code() {
    assert_eq!(RenderError::Device(-5).to_string(), "device error -5");
}

#[test]
fn not_permitted_is_the_bindings_code() {
    assert_eq!(
        MTLCommandBufferError::NotPermitted.0,
        NOT_PERMITTED as usize
    );
}

#[test]
fn a_stage_metal_lacks_is_counted() {
    use super::super::backend::asks_for_a_stage_metal_lacks as lacks;
    assert!(!lacks(&RendererConfig::new()));
    let with = |stage, choice| lacks(&RendererConfig::new().with_stage(stage, choice));
    assert!(with(RendererStage::PositionCoordinates, StageChoice::Off));
    assert!(with(RendererStage::ClampedClip, StageChoice::On));
    assert!(with(RendererStage::OpaquePath, StageChoice::On));
    assert!(with(RendererStage::PartialRedraw, StageChoice::On));
    assert!(with(RendererStage::PictureSrgbTexture, StageChoice::On));
    // A stage left alone, or turned off where Metal has none, asks for nothing.
    assert!(!with(RendererStage::PositionCoordinates, StageChoice::On));
    assert!(!with(RendererStage::ClampedClip, StageChoice::Off));
    assert!(!with(RendererStage::OpaquePath, StageChoice::Off));
    assert!(!with(RendererStage::PartialRedraw, StageChoice::Off));
    assert!(!with(RendererStage::PictureSrgbTexture, StageChoice::Off));
}

#[test]
fn a_layer_that_reads_back_other_values_is_refused() {
    use super::super::backend::LayerProperties;
    let one = 1_u8;
    let other = 2_u8;
    let device = std::ptr::from_ref(&one).cast::<()>();
    let wanted = LayerProperties::wanted(device);
    assert!(
        wanted.check_against(wanted).is_ok(),
        "what was set is accepted"
    );
    let read_back = [
        LayerProperties {
            device: None,
            ..wanted
        },
        LayerProperties {
            device: Some(std::ptr::from_ref(&other).cast::<()>()),
            ..wanted
        },
        LayerProperties {
            pixel_format: MTLPixelFormat::BGRA8Unorm,
            ..wanted
        },
        LayerProperties {
            framebuffer_only: false,
            ..wanted
        },
        LayerProperties {
            maximum_drawables: 3,
            ..wanted
        },
        LayerProperties {
            allows_timeout: false,
            ..wanted
        },
        LayerProperties {
            with_transaction: true,
            ..wanted
        },
    ];
    for (field, read) in read_back.into_iter().enumerate() {
        assert!(
            matches!(
                read.check_against(wanted),
                Err(RenderError::Unsupported("metal layer"))
            ),
            "field {field} read back other than set"
        );
    }
}

#[test]
fn the_wanted_properties_are_the_documented_ones() {
    use super::super::backend::{LayerProperties, MAX_DRAWABLES};
    let wanted = LayerProperties::wanted(std::ptr::null());
    assert_eq!(wanted.pixel_format, MTLPixelFormat::BGRA8Unorm_sRGB);
    assert!(wanted.framebuffer_only && wanted.allows_timeout && !wanted.with_transaction);
    assert_eq!(wanted.maximum_drawables, MAX_DRAWABLES as usize);
}
