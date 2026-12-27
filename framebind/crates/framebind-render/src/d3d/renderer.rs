//! The core of a Direct3D 11 renderer: the device, the pipelines, the ring, the atlases, the pictures,
//! the loop, the warnings and the timing, drawing into the target an [`Output`] gives it. `D3dBackend`
//! is a renderer over the window's swap chain; the off-screen renderer of the tests is one over an
//! [`Offscreen`](super::output::Offscreen) target.

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D11::{D3D11_QUERY_DESC, D3D11_QUERY_EVENT, ID3D11Query};
use windows::core::BOOL;

use super::atlas::Atlases;
use super::backend::D3dDevice;
use super::device::Gpu;
use super::flow::{D3dLoop, D3dOps};
use super::frame::{EncodeFrame, begin_pass, encode_draws};
use super::output::{Offscreen, Output, clear_view};
use super::pictures::Pictures;
use super::pipelines::Pipelines;
use super::report::{Timing, get_data};
use super::ring::InstanceRing;
use super::{LATENCY_WAIT_MS, WAIT_TIMED_OUT, call_error, device_error, made};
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

/// How long a wait for the GPU rests between two looks at its event query: Direct3D 11 gives no
/// bounded wait for one.
const IDLE_POLL: Duration = Duration::from_micros(50);

/// Everything a renderer draws with but its loop.
pub(crate) struct Parts<O: Output> {
    pub(crate) gpu: Gpu,
    pipelines: Pipelines,
    ring: InstanceRing,
    atlases: Atlases,
    pub(crate) pictures: Pictures,
    batches: Vec<Batch>,
    pub(crate) warnings: WarningLog,
    pub(crate) timing: Timing,
    /// The event query a wait for the GPU ends.
    idle: ID3D11Query,
    pub(crate) output: O,
}

/// A renderer: its loop and its parts.
pub(crate) struct Renderer<O: Output> {
    pub(crate) flow: D3dLoop,
    pub(crate) parts: Parts<O>,
}

impl<O: Output> Renderer<O> {
    /// A renderer on `gpu`, its pipelines, ring, timing and event query made first, then its output
    /// with `make_output`: a build with no bytecode fails before the output takes the window.
    ///
    /// # Errors
    /// `Unsupported(NO_BYTECODE)` without bytecode; `Device` when Direct3D refuses an object;
    /// `make_output`'s error.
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

    /// Draws `scene` over `clear`. A frame whose wait is late is skipped with `AcquireTimeout` and
    /// keeps its uploads for the next frame.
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

    /// Draws the kept `scene` again, with no uploads, when the frame on screen is stale.
    pub(crate) fn redraw(&mut self, scene: &Scene, clear: Rgba) -> Result<FrameStats, RenderError> {
        self.parts.warnings.next_frame();
        let mut ops = FrameOps {
            parts: &mut self.parts,
            scene,
            clear,
        };
        self.flow.redraw(&mut ops, true)
    }

    /// Queues `uploads` after the ones no frame has applied: the picture plan checks the picture
    /// steps (noting each refused step's warning), then the atlases' steps are trimmed. Whether any
    /// upload waits now.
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

    /// Submits the queued work and waits until the GPU has run it, at most [`LATENCY_WAIT_MS`]: past
    /// it `Device(WAIT_TIMED_OUT)`.
    pub(crate) fn wait_idle(&self) -> Result<(), RenderError> {
        let gpu = &self.parts.gpu;
        // SAFETY: a live event query on the context the renderer alone uses; the flush submits the
        // work queued before it.
        unsafe {
            gpu.context.End(&self.parts.idle);
            gpu.context.Flush();
        }
        let end = Instant::now() + Duration::from_millis(u64::from(LATENCY_WAIT_MS));
        loop {
            let mut done = BOOL(0);
            if get_data(gpu, &self.parts.idle, &mut done) && done.as_bool() {
                return Ok(());
            }
            if Instant::now() >= end {
                return Err(device_error(WAIT_TIMED_OUT));
            }
            std::thread::sleep(IDLE_POLL);
        }
    }

    /// The purge's picture step: clears and lets go of the textures whose release is still queued.
    pub(crate) fn release_queued_pictures(&mut self) {
        let pending = self.flow.pending_mut();
        self.parts.pictures.release_queued(&self.parts.gpu, pending);
    }

    /// Zeroes the memory the ring's next frame gets.
    pub(crate) fn wipe_ring(&mut self) -> Result<(), RenderError> {
        self.parts.ring.wipe(&self.parts.gpu)
    }

    /// The warnings due since the last call.
    pub(crate) fn take_warnings(&mut self) -> Vec<Warning> {
        self.parts.warnings.take()
    }

    /// The picture slots marked failed since the last call.
    pub(crate) fn take_failed_pictures(&mut self) -> SlotSet {
        self.parts.pictures.record().take_failed()
    }

    /// The renderer's part of a [`FrameReport`], or `None` when the app did not ask for one. `kept`
    /// is the last scene handed over, costed on the output's size with every fragment tested against
    /// its clip and glass as its fallback quads, as this backend draws it. `render_ns` is the last
    /// presented frame's CPU time to encode and present, and `gpu_ns` the GPU time of a frame two or
    /// more before the latest, `None` before one was read. `ui_ns` is 0: the host sets it.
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

/// An off-screen renderer of `surface` on `device`, for the tests and the public test handle. A side
/// of 0 or past the device's largest texture is `Device(E_INVALIDARG)`.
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
    /// The last presented frame's pixels ([`Offscreen::read`]).
    pub(crate) fn read_image(&mut self) -> Result<Image, RenderError> {
        self.parts.output.read(&self.parts.gpu)
    }
}

impl<O: Output> Drop for Renderer<O> {
    /// Clears every texture that holds glyphs, pictures or drawn pixels, zeroes the ring's next
    /// memory, then unbinds everything and submits: Direct3D frees each resource only after the work
    /// queued before its release, the clears among them.
    fn drop(&mut self) {
        let gpu = &self.parts.gpu;
        self.parts.atlases.clear_and_release(gpu);
        self.parts.pictures.clear_and_release(gpu);
        if let Some(target) = self.parts.output.target() {
            clear_view(gpu, target);
        }
        // A failed map (a removed device) leaves nothing a later frame can read.
        let _ = self.parts.ring.wipe(gpu);
        // SAFETY: the context the renderer alone uses, which drops after this; the flush submits the
        // clears.
        unsafe {
            gpu.context.ClearState();
            gpu.context.Flush();
        }
    }
}

/// An event query, for a wait on the GPU.
fn event_query(gpu: &Gpu) -> Result<ID3D11Query, RenderError> {
    let desc = D3D11_QUERY_DESC {
        Query: D3D11_QUERY_EVENT,
        MiscFlags: 0,
    };
    let mut query = None;
    // SAFETY: the description and the out pointer outlive the call.
    unsafe { gpu.device.CreateQuery(&desc, Some(&mut query)) }.map_err(call_error)?;
    made(query)
}

/// One frame of a renderer: its parts, and what it draws.
struct FrameOps<'a, O: Output> {
    parts: &'a mut Parts<O>,
    scene: &'a Scene,
    clear: Rgba,
}

impl<O: Output> D3dOps for FrameOps<'_, O> {
    fn wait_frame(&mut self) -> Result<bool, RenderError> {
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
        let planned = encode_draws(&frame)?;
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
    /// Notes the atlas plans' warnings and carries out the atlas and picture steps of `uploads`.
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
