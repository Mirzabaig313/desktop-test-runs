//! [`MetalBackend`]: the renderer that presents to a `CAMetalLayer`.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

use objc2::Message;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_metal::MTLPixelFormat;
use objc2_quartz_core::CAMetalLayer;

use super::device::{Device, Gpu, apple_family};
use super::layer::LayerOutput;
use super::pipelines::Pipelines;
use super::render_core::{RenderCore, first_rings};
use super::{MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED, Renderer};
use crate::backend::{
    Backend, BackendDeadline, FramePacket, FrameStats, Purge, RenderBackend, RenderError,
    TextureUpload, Warning,
};
use crate::geometry::Size;
use crate::purge::{Kept, PurgeOps, run_purge};
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::report::FrameReport;
use crate::scene::Scene;
use crate::warnings::WARN_STAGE_NEEDS;

/// The layer's `maximumDrawableCount`, which may be 2 or 3. `cover::PrivacyCover` in
/// `framebind-apple` relies on 2: with more, its second masked frame would not prove that the first
/// one is on the screen.
pub(crate) const MAX_DRAWABLES: u32 = 2;

/// `CAMetalLayer` takes BGRA, not RGBA.
const LAYER_FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm_sRGB;

const LAYER_UNSUPPORTED: &str = "metal layer";

/// The renderer for a window's `CAMetalLayer`. It draws each frame into the layer's next drawable
/// and presents it. The render thread owns it.
pub struct MetalBackend {
    renderer: Renderer<LayerOutput>,
    kept: Kept,
}

// SAFETY: one thread at a time uses the backend. The host builds it on the thread that owns the
// layer and then moves it to the render thread. The Metal objects are not `Send` because Metal does
// not promise concurrent use of one object, which this never does. The layer's properties are set
// and read in `new`, before the move. Afterwards the backend only calls `nextDrawable`, encodes and
// presents. No drawable outlives its frame, so none is held across a move. Retain and release are
// thread-safe, and the caller of `new` keeps its own reference to the layer, so the layer is not
// freed on the render thread.
unsafe impl Send for MetalBackend {}

impl MetalBackend {
    /// A backend that draws to `layer`, for a surface of `size` physical pixels. A size without
    /// area is allowed: nothing is drawn until [`Backend::resize`] gives it one.
    ///
    /// It retains the layer and sets its `device`, `pixelFormat` (`BGRA8Unorm_sRGB`),
    /// `framebufferOnly`, `maximumDrawableCount` (2), `allowsNextDrawableTimeout` and
    /// `presentsWithTransaction` (off). The view sets the rest: `contentsScale`, `drawableSize`,
    /// `colorspace` and `isOpaque`. When `new` fails, the layer keeps what was set.
    ///
    /// A stage choice in `config` that Metal does not have is ignored, with one
    /// `RendererStageNeeds` warning.
    ///
    /// # Errors
    ///
    /// - [`RenderError::SurfaceLost`]: the object is not a `CAMetalLayer`.
    /// - [`RenderError::Unsupported`]: there is no Metal device, or the layer did not keep a
    ///   property.
    /// - [`RenderError::Device`]: a side is above the largest texture, or Metal makes no pipeline,
    ///   buffer or queue.
    ///
    /// # Safety
    ///
    /// `layer` points to a live Objective-C object, and the call runs on the thread that owns the
    /// layer: the main thread, for a layer in a view. The caller keeps its own strong reference to
    /// the layer until the backend is dropped, so that the backend's release is never the last one.
    pub unsafe fn new(
        layer: NonNull<c_void>,
        size: Size,
        config: &RendererConfig,
    ) -> Result<MetalBackend, RenderError> {
        // SAFETY: the caller's contract is `open`'s.
        unsafe { MetalBackend::open(layer.as_ptr(), size, config) }
    }

    /// The highest `n` for which the device supports the GPU family `Apple<n>`, or 0 when it
    /// supports none. A family above 10 reads as 10.
    pub fn gpu_family(&self) -> u32 {
        apple_family(&self.renderer.core.gpu.device)
    }

    /// [`MetalBackend::new`] for a pointer that may be null, which is `SurfaceLost`.
    ///
    /// # Safety
    /// As [`MetalBackend::new`], except that `layer` may be null.
    pub(crate) unsafe fn open(
        layer: *mut c_void,
        size: Size,
        config: &RendererConfig,
    ) -> Result<MetalBackend, RenderError> {
        let usable = |side: u32| side <= MAX_TEXTURE_SIDE_PX;
        autoreleasepool(|_| {
            // SAFETY: `layer` is null or a live object (this function's contract).
            let layer = unsafe { layer_of(layer) }?;
            if !usable(size.w) || !usable(size.h) {
                return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
            }
            MetalBackend::attach(layer, size, config)
        })
    }

    fn attach(
        layer: Retained<CAMetalLayer>,
        size: Size,
        config: &RendererConfig,
    ) -> Result<MetalBackend, RenderError> {
        let gpu = Gpu::new()?;
        configure(&layer, &gpu.device)?;
        let pipelines = Pipelines::new(&gpu.device, LAYER_FORMAT)?;
        let rings = first_rings(&gpu.device)?;
        let mut core = RenderCore::new(gpu, pipelines, rings);
        core.flow.set_size(size);
        core.set_report(config.wants_frame_report());
        core.glass.limit_on(&core.gpu.device, &mut core.warnings);
        if asks_for_a_stage_metal_lacks(config) {
            core.warnings.note(WARN_STAGE_NEEDS);
        }
        Ok(MetalBackend {
            renderer: Renderer::assemble(core, LayerOutput::new(layer, size)),
            kept: Kept::default(),
        })
    }
}

/// The layer at `object`, retained. Null, or an object of another class, is `SurfaceLost`.
///
/// # Safety
/// `object` is null or points to a live Objective-C object.
unsafe fn layer_of(object: *mut c_void) -> Result<Retained<CAMetalLayer>, RenderError> {
    if object.is_null() {
        return Err(RenderError::SurfaceLost);
    }
    // SAFETY: not null, and live (this function's contract).
    let object = unsafe { &*object.cast::<AnyObject>() };
    object
        .downcast_ref::<CAMetalLayer>()
        .map(Message::retain)
        .ok_or(RenderError::SurfaceLost)
}

/// The layer properties the renderer depends on. The device is compared by its address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LayerProperties {
    pub(super) device: Option<*const ()>,
    pub(super) pixel_format: MTLPixelFormat,
    pub(super) framebuffer_only: bool,
    pub(super) maximum_drawables: usize,
    pub(super) allows_timeout: bool,
    pub(super) with_transaction: bool,
}

impl LayerProperties {
    pub(super) fn wanted(device: *const ()) -> LayerProperties {
        LayerProperties {
            device: Some(device),
            pixel_format: LAYER_FORMAT,
            framebuffer_only: true,
            maximum_drawables: MAX_DRAWABLES as usize,
            allows_timeout: true,
            with_transaction: false,
        }
    }

    fn read_from(layer: &CAMetalLayer) -> LayerProperties {
        LayerProperties {
            device: layer.device().map(|set| address_of(&set)),
            pixel_format: layer.pixelFormat(),
            framebuffer_only: layer.framebufferOnly(),
            maximum_drawables: layer.maximumDrawableCount(),
            allows_timeout: layer.allowsNextDrawableTimeout(),
            with_transaction: layer.presentsWithTransaction(),
        }
    }

    /// A layer class can override a setter, and Metal can ignore a value, so the caller compares
    /// what it reads back.
    pub(super) fn check_against(self, wanted: LayerProperties) -> Result<(), RenderError> {
        if self == wanted {
            Ok(())
        } else {
            Err(RenderError::Unsupported(LAYER_UNSUPPORTED))
        }
    }
}

fn address_of(device: &Device) -> *const () {
    std::ptr::from_ref(device).cast()
}

fn configure(layer: &CAMetalLayer, device: &Device) -> Result<(), RenderError> {
    let wanted = LayerProperties::wanted(address_of(device));
    layer.setDevice(Some(device));
    layer.setPixelFormat(wanted.pixel_format);
    layer.setFramebufferOnly(wanted.framebuffer_only);
    layer.setMaximumDrawableCount(wanted.maximum_drawables);
    layer.setAllowsNextDrawableTimeout(wanted.allows_timeout);
    layer.setPresentsWithTransaction(wanted.with_transaction);
    LayerProperties::read_from(layer).check_against(wanted)
}

/// Whether `config` turns the position-coordinates shaders off, the only ones Metal has, or turns
/// another stage on. A stage at its default asks for nothing.
pub(super) fn asks_for_a_stage_metal_lacks(config: &RendererConfig) -> bool {
    let on = |stage| config.stage_choice(stage) == StageChoice::On;
    #[cfg(any(test, feature = "lab"))]
    if on(RendererStage::PartialRedraw) || on(RendererStage::PictureSrgbTexture) {
        return true;
    }
    config.stage_choice(RendererStage::PositionCoordinates) == StageChoice::Off
        || on(RendererStage::ClampedClip)
        || on(RendererStage::OpaquePath)
}

impl Backend for MetalBackend {
    /// The view sets the layer's `drawableSize` on the main thread before this call. A side above
    /// the largest texture is `Device(METAL_ALLOCATION_FAILED)`.
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        if size.w > MAX_TEXTURE_SIDE_PX || size.h > MAX_TEXTURE_SIDE_PX {
            return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
        }
        self.renderer.output.resize(size);
        self.renderer.core.flow.set_size(size);
        Ok(())
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        let FramePacket {
            scene,
            uploads,
            clear,
        } = frame;
        let result = self.renderer.draw(&scene, uploads, clear);
        self.kept.keep(scene, clear);
        self.with_failed_pictures(result)
    }

    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        // SAFETY: this backend's `PurgeOps::wait_idle` is `wait_all_slots`, which returns `Ok` only
        // once every slot's frame is done, so no command buffer reads an instance buffer, a staging
        // buffer or an atlas.
        unsafe { run_purge(self, purge) }
    }
}

impl RenderBackend for MetalBackend {
    fn take_warnings(&mut self) -> Vec<Warning> {
        self.renderer.take_warnings()
    }

    fn flush_warnings(&mut self) -> Vec<Warning> {
        self.renderer.core.warnings.flush()
    }

    fn take_spare_scene(&mut self) -> Option<Scene> {
        self.kept.spare.take()
    }

    fn stale(&self) -> bool {
        self.kept.last.is_some() && self.renderer.core.flow.stale()
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        let result = self
            .on_last_scene(|renderer, scene, clear| {
                renderer.core.redraw(&mut *renderer.output, scene, clear)
            })
            .unwrap_or_else(|| Ok(FrameStats::default()));
        self.with_failed_pictures(result)
    }

    /// Counts the frames whose present was committed, whether or not the screen has shown them.
    fn presented_frames(&self) -> u64 {
        self.renderer.committed_frames()
    }

    fn deadline(&self) -> Option<Arc<BackendDeadline>> {
        Some(Arc::clone(&self.renderer.core.gpu.deadline))
    }

    /// `None` when the config asked for no report. The numbers are not all of one frame:
    /// `render_ns` is of the last committed draw, `gpu_ns` of a draw two or three before it (`None`
    /// until one was read), and `cost` is the last scene handed over, on the layer's size. The host
    /// sets `ui_ns`.
    fn frame_report(&self) -> Option<FrameReport> {
        let kept = self.kept.last.as_ref().map(|(scene, _)| scene);
        self.renderer.frame_report(kept)
    }
}

impl MetalBackend {
    /// A frame that failed leaves the failed slots for the next one that succeeds.
    fn with_failed_pictures(
        &mut self,
        result: Result<FrameStats, RenderError>,
    ) -> Result<FrameStats, RenderError> {
        result.map(|stats| FrameStats {
            failed_pictures: self.renderer.take_failed_pictures(),
            ..stats
        })
    }

    /// Runs `step` over the last scene, if there is one, and keeps the scene.
    fn on_last_scene<R>(
        &mut self,
        step: impl FnOnce(&mut Renderer<LayerOutput>, &Scene, crate::color::Rgba) -> R,
    ) -> Option<R> {
        let (scene, clear) = self.kept.last.take()?;
        let result = step(&mut self.renderer, &scene, clear);
        self.kept.last = Some((scene, clear));
        Some(result)
    }
}

#[cfg(test)]
impl MetalBackend {
    pub(super) fn drop_after_failed_wait(self) {
        self.renderer.drop_after_failed_wait();
    }

    pub(super) fn core(&mut self) -> &mut RenderCore {
        &mut self.renderer.core
    }

    pub(super) fn glass_textures(
        &self,
    ) -> Vec<Retained<objc2::runtime::ProtocolObject<dyn objc2_metal::MTLTexture>>> {
        self.renderer.core.glass.textures()
    }
}

impl PurgeOps for MetalBackend {
    fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool {
        self.renderer.core.queue_uploads(uploads)
    }

    fn image_count(&self) -> u32 {
        self.renderer.core.flow.purge_image_count()
    }

    fn has_last_scene(&self) -> bool {
        self.kept.last.is_some()
    }

    fn present_last(&mut self) -> Result<bool, RenderError> {
        let before = self.renderer.core.flow.committed();
        self.on_last_scene(|renderer, scene, clear| {
            renderer.draw(scene, Vec::new(), clear).map(|_| ())
        })
        .unwrap_or(Ok(()))?;
        Ok(self.renderer.core.flow.committed_since(before))
    }

    fn wait_idle(&mut self) -> Result<(), RenderError> {
        self.renderer.core.wait_all_slots()
    }

    unsafe fn free_released_pictures(&mut self) -> Result<(), RenderError> {
        self.renderer.core.free_released_pictures()
    }

    unsafe fn free_glass_images(&mut self) -> Result<(), RenderError> {
        self.renderer.core.release_glass_targets()
    }

    unsafe fn wipe_ring_and_staging(&mut self) {
        // SAFETY: `run_purge` calls this only after `wait_idle`, which is `wait_all_slots`,
        // returned `Ok`.
        unsafe { self.renderer.core.wipe_ring_and_staging() };
    }

    unsafe fn clear_waiting_atlases(&mut self) -> Result<(), RenderError> {
        // SAFETY: as above.
        unsafe { self.renderer.core.zero_waiting_atlases() };
        Ok(())
    }

    fn always_clears_atlases(&self) -> bool {
        true
    }

    fn wipe_scenes(&mut self, keep_last: bool) {
        self.kept.wipe_scenes(keep_last);
    }

    /// Metal draws every frame in full and keeps no damage. The glass backdrops are what it keeps
    /// of the screen. They go before the presents, which may draw new ones, and those go in
    /// [`PurgeOps::free_glass_images`].
    fn forget_damage(&mut self) {
        // What was not cleared still waits, and the purge's picture step clears it and returns the
        // error.
        let _ = self.renderer.core.release_glass_targets();
    }
}
