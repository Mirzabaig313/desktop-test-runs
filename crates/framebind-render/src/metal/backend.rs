//! `MetalBackend`: the Metal renderer that presents to a `CAMetalLayer`.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

use objc2::Message;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_metal::MTLPixelFormat;
use objc2_quartz_core::CAMetalLayer;

use super::device::{Device, Gpu, SharedBuffer, apple_family};
use super::layer::LayerOutput;
use super::pipelines::Pipelines;
use super::render_core::RenderCore;
use super::{MAX_TEXTURE_SIDE_PX, METAL_ALLOCATION_FAILED, Renderer};
use crate::backend::{
    Backend, BackendDeadline, FramePacket, FrameStats, Purge, RenderBackend, RenderError,
    TextureUpload, Warning,
};
use crate::frame::RING_BYTES;
use crate::geometry::Size;
use crate::purge::{Kept, PurgeOps, run_purge};
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::report::FrameReport;
use crate::scene::Scene;
use crate::warnings::WARN_STAGE_NEEDS;

/// How many drawables the layer keeps: `maximumDrawableCount`, the fewer of the two counts Metal
/// allows (2 and 3). A purge presents at most this minus one times, since the drawable on screen
/// shows the kept scene already.
/// `framebind-apple`'s privacy cover (`cover::PrivacyCover::frame_asked`) counts on two: with more, more
/// masked frames would have to follow the first before it is known to show.
pub(crate) const MAX_DRAWABLES: u32 = 2;

/// The pixel format of the layer, and so of the pipelines: BGRA, sRGB-encoded on write, the order
/// `CAMetalLayer` takes.
const LAYER_FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm_sRGB;

/// The `Unsupported` text of a layer property that reads back other than it was set.
const LAYER_UNSUPPORTED: &str = "metal layer";

/// The renderer for a window's `CAMetalLayer`: it draws each frame into the layer's next
/// drawable and presents it. The render thread owns it, as it owns the Vulkan backend on
/// Android.
pub struct MetalBackend {
    renderer: Renderer<LayerOutput>,
    kept: Kept,
}

// SAFETY: the backend is used from one thread at a time: the host builds it on the thread that
// owns the layer (the main thread, for a layer in a view), moves it to the render thread, and
// does not touch it from two threads at once. Off the building thread it calls only
// `nextDrawable` on the layer, command buffer encoding and the present. The SDK's
// `CAMetalLayer.h` has no thread note for `nextDrawable`; a windowless layer handed out drawables
// to another thread on macOS 27.0 (the layer tests), and a layer in a window is checked by the
// Catalyst `--check` run. The layer's properties are set and read in `new`, before the move, and
// never again. The Metal objects it holds (buffers, textures, command buffers, the drawable of a
// frame in flight) are not `Send` in the bindings because Metal does not promise concurrent use
// of one object, which one thread at a time does not need; the drawable never outlives its
// frame, so none is held across a move. Releasing a retained object is thread-safe, and the
// backend's release of the layer is never the last one: the view owns the layer and the shell
// destroys the host (and so this backend, on the render thread) before it releases the view, so
// the layer is not freed on a thread that is not its own.
unsafe impl Send for MetalBackend {}

impl MetalBackend {
    /// A backend that draws to `layer`, for a surface of `size` physical pixels (a size without
    /// area is allowed: nothing is drawn until [`Backend::resize`] gives it one). It checks that
    /// the object is a `CAMetalLayer`, retains it for the backend's life, sets its `device`,
    /// `pixelFormat` (`BGRA8Unorm_sRGB`), `framebufferOnly`, `maximumDrawableCount` (2),
    /// `allowsNextDrawableTimeout` and `presentsWithTransaction` (off), and reads each back. The
    /// view sets the rest (`contentsScale`, `drawableSize`, `colorspace`, `isOpaque`).
    ///
    /// The config's stage choices beyond the position-coordinates shaders are not honoured: a
    /// choice that asks for one is ignored and counted once as a `RendererStageNeeds` warning.
    ///
    /// # Errors
    ///
    /// [`RenderError::SurfaceLost`] when the object is not a `CAMetalLayer`;
    /// [`RenderError::Unsupported`] when the machine has no Metal device or a layer property
    /// reads back other than it was set; [`RenderError::Device`] for a side above the largest
    /// texture Metal makes here, or when Metal makes no pipeline, buffer or queue. A layer whose
    /// properties read back other than they were set keeps the values `new` set.
    ///
    /// # Safety
    ///
    /// `layer` points to a live Objective-C object for the whole call, and the call runs on the
    /// thread that owns the layer (the main thread, for a layer in a view). After it returns the
    /// backend may move to another thread, which then calls only `nextDrawable` on the layer.
    /// The caller keeps its own strong reference to the layer until the backend is dropped (a view
    /// owns its layer, and the shell destroys the host before it releases the view), so the
    /// backend's release of the layer is never the last one.
    pub unsafe fn new(
        layer: NonNull<c_void>,
        size: Size,
        config: &RendererConfig,
    ) -> Result<MetalBackend, RenderError> {
        // SAFETY: the caller's contract is `open`'s.
        unsafe { MetalBackend::open(layer.as_ptr(), size, config) }
    }

    /// The highest `n` for which the device supports the GPU family `Apple<n>`, or 0 when it
    /// supports none (the host logs it as `metal=apple<n>`). It asks about families up to
    /// `Apple10`, the last one the bindings name, so a later family reads as 10.
    pub fn gpu_family(&self) -> u32 {
        apple_family(&self.renderer.core.gpu.device)
    }

    /// [`MetalBackend::new`] for a pointer that may be null, which is `SurfaceLost`: the
    /// check the C entry point shares.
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
            // SAFETY: the caller's contract: a live object (or null, which `layer_of` checks).
            let layer = unsafe { layer_of(layer) }?;
            if !usable(size.w) || !usable(size.h) {
                return Err(RenderError::Device(METAL_ALLOCATION_FAILED));
            }
            MetalBackend::attach(layer, size, config)
        })
    }

    /// A backend over `layer`. When `configure` fails with `Unsupported("metal layer")`, the
    /// layer has already been changed: its device, pixel format and the other properties hold
    /// what was set, and the caller's layer is left so.
    fn attach(
        layer: Retained<CAMetalLayer>,
        size: Size,
        config: &RendererConfig,
    ) -> Result<MetalBackend, RenderError> {
        let gpu = Gpu::new()?;
        configure(&layer, &gpu.device)?;
        let pipelines = Pipelines::new(&gpu.device, LAYER_FORMAT)?;
        let ring = SharedBuffer::new(&gpu.device, RING_BYTES)?;
        let mut core = RenderCore::new(gpu, pipelines, ring);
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

/// The `CAMetalLayer` `object` points to, retained. A null pointer, or an object of another
/// class, is `SurfaceLost`, with nothing retained.
///
/// # Safety
/// `object` is null or points to a live Objective-C object.
unsafe fn layer_of(object: *mut c_void) -> Result<Retained<CAMetalLayer>, RenderError> {
    if object.is_null() {
        return Err(RenderError::SurfaceLost);
    }
    // SAFETY: not null (checked above) and live (this function's contract), for this call.
    let object = unsafe { &*object.cast::<AnyObject>() };
    object
        .downcast_ref::<CAMetalLayer>()
        .map(Message::retain)
        .ok_or(RenderError::SurfaceLost)
}

/// The layer properties the renderer depends on, as set or as read back. The device is its
/// address: a layer holds the one device it was given, and two device objects are equal only
/// when they are the same object.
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
    /// What `configure` sets on a layer for the device at `device`.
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

    /// What `layer` holds now.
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

    /// `Ok` when `self`, read back from a layer, is what was wanted; a layer that keeps another
    /// value (a layer class that overrides a setter, or a count Metal ignores) is
    /// `Unsupported("metal layer")`.
    pub(super) fn check_against(self, wanted: LayerProperties) -> Result<(), RenderError> {
        if self == wanted {
            Ok(())
        } else {
            Err(RenderError::Unsupported(LAYER_UNSUPPORTED))
        }
    }
}

/// The address of the object `device` points to.
fn address_of(device: &Device) -> *const () {
    std::ptr::from_ref(device).cast()
}

/// Sets the layer properties the renderer depends on and reads each back
/// ([`LayerProperties::check_against`]).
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

/// Whether `config` chooses a stage this backend does not have: the position-coordinates
/// shaders turned off (it has only those), or any other stage turned on. A stage left at its
/// default asks for nothing.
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
    /// Records the size the host wants. The layer's `drawableSize` is the view's to set, on the
    /// main thread, before this call. A side above the largest texture Metal makes is
    /// `Device(METAL_ALLOCATION_FAILED)`, and the size is not recorded.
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
        // SAFETY: `PurgeOps::wait_idle` of this backend is `wait_all_slots`, which returns `Ok`
        // only once every slot's frame is done, so no command buffer reads the ring or a staging
        // buffer.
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

    /// The frames committed with their present encoded, whether or not the GPU has run them or the
    /// screen has shown them.
    fn presented_frames(&self) -> u64 {
        self.renderer.committed_frames()
    }

    fn deadline(&self) -> Option<Arc<BackendDeadline>> {
        Some(Arc::clone(&self.renderer.core.gpu.deadline))
    }

    /// The backend's part of a [`FrameReport`], or `None` when the config did not ask for one
    /// (`RendererConfig::wants_frame_report`), decided as the Vulkan backend decides it. The
    /// numbers are the latest the backend has, and not all of one frame: `render_ns` is the last
    /// committed draw's CPU time to record and commit, `gpu_ns` is the GPU time of a draw two or
    /// three before the latest (`GPUEndTime - GPUStartTime` of a command buffer whose status is
    /// `Completed`: the buffer is taken where the next draw of the same slot waits for it and,
    /// when it is not yet `Completed` then, kept and read at a later report), `None` before one
    /// was read, and `cost` is the cost of the kept scene on the layer's size as Metal draws it
    /// ([`Scene::cost`]). A draw skipped at the slot wait leaves both times; one skipped for its
    /// drawable leaves `render_ns`; a read of 0 keeps the earlier `gpu_ns`. The kept scene is the
    /// last one handed over. `ui_ns` is 0: the host sets it.
    fn frame_report(&self) -> Option<FrameReport> {
        let kept = self.kept.last.as_ref().map(|(scene, _)| scene);
        self.renderer.frame_report(kept)
    }
}

impl MetalBackend {
    /// `result` with the picture slots marked failed since the last frame's statistics, on success. A
    /// frame that failed keeps them for the next one that succeeds, as the Vulkan backend does.
    fn with_failed_pictures(
        &mut self,
        result: Result<FrameStats, RenderError>,
    ) -> Result<FrameStats, RenderError> {
        result.map(|stats| FrameStats {
            failed_pictures: self.renderer.take_failed_pictures(),
            ..stats
        })
    }

    /// Runs `step` over the kept last scene, keeping it; `None` without one.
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
    /// Drops the backend as if the wait for the GPU had failed: by value, so nothing uses it
    /// afterwards.
    pub(super) fn drop_after_failed_wait(self) {
        self.renderer.drop_after_failed_wait();
    }

    /// The renderer's core.
    pub(super) fn core(&mut self) -> &mut RenderCore {
        &mut self.renderer.core
    }

    /// The textures of the glass pass's targets.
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
        // SAFETY: `run_purge` calls this only after `wait_idle` returned `Ok`, which is
        // `wait_all_slots` (this method's contract).
        unsafe { self.renderer.core.wipe_ring_and_staging() };
    }

    fn wipe_scenes(&mut self, keep_last: bool) {
        self.kept.wipe_scenes(keep_last);
    }

    /// Metal keeps no damage state: every frame is drawn in full. What it keeps of the screen is the
    /// glass pass's backdrops: they are zeroed and let go before the presents, which may draw new ones.
    /// Those go in [`PurgeOps::free_glass_images`], so after it there is nothing left here.
    fn forget_damage(&mut self) {
        // An error is not lost: what was not cleared still waits, and the purge's picture step clears it
        // with its own textures and returns that clear's error.
        let _ = self.renderer.core.release_glass_targets();
    }
}
