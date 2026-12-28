//! The core of a Direct3D 11 renderer, which draws into the target an [`Output`] gives it: a
//! window's swap chain or an [`Offscreen`](super::output::Offscreen) texture.

use std::time::Instant;

use windows::Win32::Graphics::Direct3D11::ID3D11Query;

use super::atlas::Atlases;
use super::backend::D3dDevice;
use super::device::Gpu;
use super::flow::{D3dLoop, D3dOps};
use super::frame::{EncodeFrame, begin_pass, encode_draws};
use super::gpu_wait::{end_query, event_query, wait_for_query};
use super::output::{Offscreen, Output, clear_view};
use super::pictures::Pictures;
use super::pipelines::Pipelines;
use super::report::Timing;
use super::ring::InstanceRing;
use super::{WAIT_TIMED_OUT, device_error};
use crate::backend::{
    FrameStats, RenderError, SlotSet, TextureUpload, WARN_RING_OVERFLOW, Warning,
};
use crate::color::Rgba;
use crate::cost::ClipRouting;
use crate::draw_plan::GlassForm;
use crate::geometry::Size;
use crate::report::FrameReport;
use crate::scene::{Batch, Scene};
use crate::testing::reference::Image;
use crate::warnings::WarningLog;

/// Everything a renderer draws with but its loop.
pub(crate) struct Parts<O: Output> {
    pub(crate) gpu: Gpu,
    pipelines: Pipelines,
    pub(crate) ring: InstanceRing,
    atlases: Atlases,
    pub(crate) pictures: Pictures,
    batches: Vec<Batch>,
    pub(crate) warnings: WarningLog,
    pub(crate) timing: Timing,
    /// The event query of [`Renderer::wait_idle`].
    idle: ID3D11Query,
    pub(crate) output: O,
}

pub(crate) struct Renderer<O: Output> {
    pub(crate) flow: D3dLoop,
    pub(crate) parts: Parts<O>,
}

impl<O: Output> Renderer<O> {
    /// Makes the output last, so that a build with no bytecode fails before it takes the window.
    pub(crate) fn new(
        gpu: Gpu,
        make_output: impl FnOnce(&Gpu) -> Result<O, RenderError>,
    ) -> Result<Renderer<O>, RenderError> {
        let pipelines = Pipelines::new(&gpu)?;
        let ring = InstanceRing::new(&gpu)?;
        let timing = Timing::new(&gpu)?;
        let idle = event_query(&gpu)?;
        let output = make_output(&gpu)?;
        Ok(Renderer {
            flow: D3dLoop::new(gpu.max_side()),
            parts: Parts {
                gpu,
                pipelines,
                ring,
                atlases: Atlases::default(),
                pictures: Pictures::new(),
                batches: Vec::new(),
                warnings: WarningLog::default(),
                timing,
                idle,
                output,
            },
        })
    }

    /// A frame whose wait is late is skipped with `AcquireTimeout`, and its uploads wait for the
    /// next one.
    pub(crate) fn draw(
        &mut self,
        scene: &Scene,
        uploads: Vec<TextureUpload>,
        clear: Rgba,
    ) -> Result<FrameStats, RenderError> {
        self.queue_uploads(uploads);
        self.parts.warnings.next_frame();
        let mut ops = FrameOps {
            parts: &mut self.parts,
            scene,
            clear,
        };
        // Queued above, through the picture plan.
        self.flow.draw(&mut ops, Vec::new())
    }

    /// Draws `scene` again when the frame on screen is stale.
    pub(crate) fn redraw(&mut self, scene: &Scene, clear: Rgba) -> Result<FrameStats, RenderError> {
        self.parts.warnings.next_frame();
        let mut ops = FrameOps {
            parts: &mut self.parts,
            scene,
            clear,
        };
        self.flow.redraw(&mut ops, true)
    }

    /// Queues `uploads` after the ones that wait. The picture plan refuses invalid steps with a
    /// warning. Returns whether any upload waits.
    pub(crate) fn queue_uploads(&mut self, uploads: Vec<TextureUpload>) -> bool {
        let max_side = self.parts.gpu.max_side();
        let warnings = &mut self.parts.warnings;
        let pending = self.flow.pending_mut();
        self.parts
            .pictures
            .record()
            .queue_with_atlases(pending, uploads, max_side, &mut |kind| warnings.note(kind));
        !pending.is_empty()
    }

    /// Submits the queued work and waits until the GPU has run it. `Device(WAIT_TIMED_OUT)` when it
    /// does not finish in time.
    pub(crate) fn wait_idle(&self) -> Result<(), RenderError> {
        let gpu = &self.parts.gpu;
        end_query(gpu, &self.parts.idle);
        if wait_for_query(gpu, &self.parts.idle)? {
            Ok(())
        } else {
            Err(device_error(WAIT_TIMED_OUT))
        }
    }

    /// Clears and frees the pictures whose release no frame drew.
    pub(crate) fn release_queued_pictures(&mut self) {
        let pending = self.flow.pending_mut();
        self.parts.pictures.release_queued(&self.parts.gpu, pending);
    }

    /// Zeroes the ring. Call it only after [`Renderer::wait_idle`].
    pub(crate) fn wipe_ring(&mut self) -> Result<(), RenderError> {
        self.parts.ring.wipe(&self.parts.gpu)
    }

    pub(crate) fn take_warnings(&mut self) -> Vec<Warning> {
        self.parts.warnings.take()
    }

    /// The picture slots that failed since the last call.
    pub(crate) fn take_failed_pictures(&mut self) -> SlotSet {
        self.parts.pictures.record().take_failed()
    }

    /// `None` when the app asked for no report. `kept` is the last scene handed over. The GPU time
    /// is that of a frame three or more before the latest. The host sets `ui_ns`.
    pub(crate) fn frame_report(&self, kept: Option<&Scene>) -> Option<FrameReport> {
        let timing = &self.parts.timing;
        FrameReport::of_kept_frame(
            timing.is_on(),
            timing.render_ns(),
            timing.gpu_ns(),
            kept,
            None,
            self.parts.output.size(),
            (ClipRouting::FragmentTest, GlassForm::Fallback),
        )
    }
}

/// A side of 0 or past the device's largest texture is `Device(E_INVALIDARG)`.
pub(crate) fn open_offscreen(
    surface: Size,
    device: D3dDevice,
) -> Result<Renderer<Offscreen>, RenderError> {
    let gpu = Gpu::open(device)?;
    let usable = |side: u32| (1..=gpu.max_side()).contains(&side);
    if !usable(surface.w) || !usable(surface.h) {
        return Err(device_error(windows::Win32::Foundation::E_INVALIDARG.0));
    }
    let mut renderer = Renderer::new(gpu, |gpu| Offscreen::new(gpu, surface))?;
    renderer.flow.set_size(surface);
    Ok(renderer)
}

impl Renderer<Offscreen> {
    pub(crate) fn read_image(&mut self) -> Result<Image, RenderError> {
        self.parts.output.read(&self.parts.gpu)
    }
}

impl<O: Output> Drop for Renderer<O> {
    /// Direct3D frees each resource only after the work queued before its release, the clears among
    /// them.
    fn drop(&mut self) {
        let gpu = &self.parts.gpu;
        self.parts.atlases.clear_and_release(gpu);
        self.parts.pictures.clear_and_release(gpu);
        if let Some(target) = self.parts.output.target() {
            clear_view(gpu, target);
        }
        // A GPU that does not finish in time may still read the ring, so it is not wiped then.
        if self.wait_idle().is_ok() {
            let _ = self.parts.ring.wipe(gpu);
        }
        // SAFETY: only the renderer uses the context, which drops after this.
        unsafe {
            gpu.context.ClearState();
            gpu.context.Flush();
        }
    }
}

struct FrameOps<'a, O: Output> {
    parts: &'a mut Parts<O>,
    scene: &'a Scene,
    clear: Rgba,
}

impl<O: Output> D3dOps for FrameOps<'_, O> {
    fn wait_frame(&mut self, half: usize) -> Result<bool, RenderError> {
        // The ring first: a wait for the output that succeeds uses up its signal, and without a
        // present after it the next wait would never end.
        if !self.parts.ring.wait(&self.parts.gpu, half)? {
            return Ok(false);
        }
        self.parts.output.wait()
    }

    fn encode_and_present(
        &mut self,
        half: usize,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError> {
        let start = Instant::now();
        self.apply_uploads(uploads)?;
        let parts = &mut *self.parts;
        let packed = parts.ring.pack(&parts.gpu, half, self.scene)?;
        if packed.dropped {
            parts.warnings.note(WARN_RING_OVERFLOW);
        }
        self.scene.batches_into(&mut parts.batches);
        let target = parts
            .output
            .target()
            .cloned()
            .ok_or(RenderError::Unsupported("d3d target"))?;
        parts.timing.begin_frame(&parts.gpu);
        begin_pass(
            &parts.gpu,
            &parts.pipelines,
            &target,
            parts.output.size(),
            self.clear,
        );
        let frame = EncodeFrame {
            gpu: &parts.gpu,
            pipelines: &parts.pipelines,
            ring: parts.ring.buffer(),
            arrays: packed.arrays,
            batches: &parts.batches,
            viewport: parts.output.size(),
            atlases: parts.atlases.views(),
            pictures: &self.scene.pictures,
            picture_slots: &parts.pictures,
        };
        let planned = encode_draws(&frame);
        // After a failure too, as some of its draws may be queued.
        parts.ring.note_drawn(&parts.gpu, half);
        let planned = planned?;
        if let Some(kind) = parts.pictures.record().note_planned(planned) {
            parts.warnings.note(kind);
        }
        parts.timing.end_frame(&parts.gpu);
        #[cfg(test)]
        if let Some(code) = super::tests::told_finish() {
            return Err(device_error(code));
        }
        parts.output.finish(&parts.gpu)?;
        let elapsed = start.elapsed();
        parts.timing.note_render(elapsed);
        Ok(FrameStats {
            record_and_submit_us: u32::try_from(elapsed.as_micros()).unwrap_or(u32::MAX),
            ..FrameStats::default()
        })
    }

    fn warn(&mut self, kind: &'static str) {
        self.parts.warnings.note(kind);
    }
}

impl<O: Output> FrameOps<'_, O> {
    fn apply_uploads(&mut self, uploads: &[TextureUpload]) -> Result<(), RenderError> {
        let parts = &mut *self.parts;
        let plans = parts.atlases.plans(uploads, parts.gpu.max_side());
        for &warning in plans[0].warnings.iter().chain(&plans[1].warnings) {
            parts.warnings.note(warning);
        }
        parts.atlases.apply(&parts.gpu, &plans)?;
        parts
            .pictures
            .apply(&parts.gpu, uploads, &mut parts.warnings);
        Ok(())
    }
}
