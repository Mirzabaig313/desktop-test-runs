//! `D3dBackend`: the Direct3D 11 renderer that presents to a window's flip-model swap chain.

use std::ffi::c_void;
use std::ptr::NonNull;

use super::device::Gpu;
use super::renderer::Renderer;
use super::swapchain::Swapchain;
use super::{asks_for_a_stage_d3d_lacks, device_error};
use crate::backend::{
    Backend, FramePacket, FrameStats, Purge, RenderBackend, RenderError, TextureUpload, Warning,
};
use crate::color::Rgba;
use crate::geometry::Size;
use crate::purge::{Kept, PurgeOps, run_purge};
use crate::renderer_config::RendererConfig;
use crate::report::FrameReport;
use crate::scene::Scene;
use crate::warnings::WARN_STAGE_NEEDS;

/// The device a [`D3dBackend`] draws on. The backend never falls back from one to the other: a host
/// that wants a fallback makes a backend of the other kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum D3dDevice {
    /// The adapter DXGI ranks first for minimum power (`EnumAdapterByGpuPreference`), usually the
    /// integrated GPU of a laptop; on a machine with no GPU driver, the Basic Render Driver, which
    /// draws on the CPU.
    Hardware,
    /// WARP, Direct3D 11 on the CPU, which every Windows has: the last resort of a machine whose GPU
    /// driver fails.
    Warp,
}

/// The renderer for a window: it draws each frame into the swap chain's back buffer and presents it.
/// The render thread owns it, as it owns the Vulkan backend.
pub struct D3dBackend {
    renderer: Renderer<Swapchain>,
    kept: Kept,
}

impl D3dBackend {
    /// A backend on `device` that draws to the window `hwnd` (an `HWND`), for a surface of `size`
    /// physical pixels (a size without area is allowed: nothing is drawn until [`Backend::resize`]
    /// gives it one). It makes the device at feature level 11_1 down to 10_0, the pipelines from the
    /// embedded bytecode, then a flip-model swap chain of two buffers for the window, with the frame
    /// latency waitable object at a maximum latency of 1, and turns off DXGI's watch of the window's
    /// messages and its Alt+Enter.
    ///
    /// The config's stage choices beyond the position-coordinates shaders are not honoured: a choice
    /// that asks for one is ignored and counted once as a `RendererStageNeeds` warning.
    ///
    /// # Errors
    ///
    /// [`RenderError::Unsupported`] when this build holds no bytecode for a shader;
    /// [`RenderError::Device`] with the `HRESULT` of the call that failed: no adapter, no device at
    /// any of the feature levels, no swap chain for the window, or a pipeline, buffer or query
    /// Direct3D refuses, and `E_INVALIDARG` for a side past the device's largest texture.
    ///
    /// # Safety
    ///
    /// `hwnd` is a live window of this process, and stays alive until the backend is dropped. The
    /// backend may move to another thread after it returns; it presents and resizes from there.
    pub unsafe fn new(
        hwnd: NonNull<c_void>,
        device: D3dDevice,
        size: Size,
        config: &RendererConfig,
    ) -> Result<D3dBackend, RenderError> {
        let gpu = Gpu::open(device)?;
        if size.w > gpu.max_side() || size.h > gpu.max_side() {
            return Err(device_error(windows::Win32::Foundation::E_INVALIDARG.0));
        }
        let renderer = Renderer::new(gpu, |gpu| {
            // SAFETY: the window is live and outlives the swap chain, which the backend holds (this
            // function's contract).
            unsafe { Swapchain::new(gpu, hwnd, size) }
        })?;
        let mut backend = D3dBackend {
            renderer,
            kept: Kept::default(),
        };
        backend.renderer.flow.set_size(size);
        let parts = &mut backend.renderer.parts;
        parts.timing.set_on(config.wants_frame_report());
        if asks_for_a_stage_d3d_lacks(config) {
            parts.warnings.note(WARN_STAGE_NEEDS);
        }
        Ok(backend)
    }

    /// Whether the device draws on the CPU: WARP, or a `Hardware` device on the Basic Render Driver of
    /// a machine with no GPU driver. The host logs it, so a report shows a frame drawn on the CPU.
    pub fn is_software(&self) -> bool {
        self.renderer.parts.gpu.software
    }

    /// `result` with the picture slots marked failed since the last frame's statistics, on success. A
    /// frame that failed keeps them for the next one that succeeds, as the other backends do.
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
        step: impl FnOnce(&mut Renderer<Swapchain>, &Scene, Rgba) -> R,
    ) -> Option<R> {
        let (scene, clear) = self.kept.last.take()?;
        let result = step(&mut self.renderer, &scene, clear);
        self.kept.last = Some((scene, clear));
        Some(result)
    }
}

impl Backend for D3dBackend {
    /// Resizes the swap chain's buffers to `size` when it has an area; a size without one draws
    /// nothing until the next resize. A side past the device's largest texture is
    /// `Device(E_INVALIDARG)`, and the size is not recorded.
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        let parts = &mut self.renderer.parts;
        let max = parts.gpu.max_side();
        if size.w > max || size.h > max {
            return Err(device_error(windows::Win32::Foundation::E_INVALIDARG.0));
        }
        parts.output.resize(&parts.gpu, size)?;
        self.renderer.flow.set_size(size);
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
        // SAFETY: `PurgeOps::wait_idle` of this backend is `Renderer::wait_idle`, which returns `Ok`
        // only once the GPU has run every queued command, so none reads the ring.
        unsafe { run_purge(self, purge) }
    }
}

impl RenderBackend for D3dBackend {
    fn take_warnings(&mut self) -> Vec<Warning> {
        self.renderer.take_warnings()
    }

    fn flush_warnings(&mut self) -> Vec<Warning> {
        self.renderer.parts.warnings.flush()
    }

    fn take_spare_scene(&mut self) -> Option<Scene> {
        self.kept.spare.take()
    }

    fn stale(&self) -> bool {
        self.kept.last.is_some() && self.renderer.flow.stale()
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        let result = self
            .on_last_scene(|renderer, scene, clear| renderer.redraw(scene, clear))
            .unwrap_or_else(|| Ok(FrameStats::default()));
        self.with_failed_pictures(result)
    }

    fn presented_frames(&self) -> u64 {
        self.renderer.flow.presented()
    }

    /// The backend's part of a [`FrameReport`], or `None` when the config did not ask for one
    /// (`RendererConfig::wants_frame_report`). The numbers are the latest the backend has, and not all
    /// of one frame: `render_ns` is the last presented frame's CPU time to encode and present,
    /// `gpu_ns` the GPU time of a frame two or more before the latest (its timestamp queries, read
    /// without a wait), `None` before one was read, and `cost` the cost of the kept scene on the swap
    /// chain's size as this backend draws it ([`Scene::cost`]). `ui_ns` is 0: the host sets it.
    fn frame_report(&self) -> Option<FrameReport> {
        let kept = self.kept.last.as_ref().map(|(scene, _)| scene);
        self.renderer.frame_report(kept)
    }
}

impl PurgeOps for D3dBackend {
    fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool {
        self.renderer.queue_uploads(uploads)
    }

    fn image_count(&self) -> u32 {
        self.renderer.flow.purge_image_count()
    }

    fn has_last_scene(&self) -> bool {
        self.kept.last.is_some()
    }

    fn present_last(&mut self) -> Result<bool, RenderError> {
        let before = self.renderer.flow.presented();
        self.on_last_scene(|renderer, scene, clear| {
            renderer.draw(scene, Vec::new(), clear).map(|_| ())
        })
        .unwrap_or(Ok(()))?;
        Ok(self.renderer.flow.presented_since(before))
    }

    fn wait_idle(&mut self) -> Result<(), RenderError> {
        self.renderer.wait_idle()
    }

    /// Clears and lets go of the pictures whose release is still queued. Direct3D frees each texture
    /// only after the clear queued before its release, so this step cannot fail.
    unsafe fn free_released_pictures(&mut self) -> Result<(), RenderError> {
        self.renderer.release_queued_pictures();
        Ok(())
    }

    /// This backend runs no glass pass, so it holds no image of one: nothing to free.
    unsafe fn free_glass_images(&mut self) -> Result<(), RenderError> {
        Ok(())
    }

    /// Zeroes the ring; the staging is the driver's own. A failed map (a removed device) leaves it as it
    /// is; the host drops the backend after that device's next error.
    unsafe fn wipe_ring_and_staging(&mut self) {
        let _ = self.renderer.wipe_ring();
    }

    fn wipe_scenes(&mut self, keep_last: bool) {
        self.kept.wipe_scenes(keep_last);
    }

    /// This backend keeps no damage state and no glass backdrop: every frame is drawn in full.
    fn forget_damage(&mut self) {}
}
