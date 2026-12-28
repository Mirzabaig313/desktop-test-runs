//! The core of a Direct3D 11 renderer, which draws into the target an [`Output`] gives it: a
//! window's swap chain or an [`Offscreen`](super::output::Offscreen) texture.

use std::time::Instant;

use windows::Win32::Graphics::Direct3D11::{ID3D11DepthStencilView, ID3D11Query};

use super::atlas::Atlases;
use super::backend::D3dDevice;
use super::depth::Depth;
use super::device::Gpu;
use super::flow::{D3dLoop, D3dOps};
use super::frame::{EncodeFrame, begin_pass, encode_draws};
use super::gpu_wait::{end_query, event_query, wait_for_query};
use super::output::{Offscreen, Output, clear_view};
use super::pictures::Pictures;
use super::pipelines::Pipelines;
use super::report::Timing;
use super::ring::InstanceRing;
use super::shaders::ShaderGroup;
use super::{D3dStages, WAIT_TIMED_OUT, device_error, stages_of};
use crate::backend::{
    FrameStats, RenderError, SlotSet, TextureUpload, WARN_RING_OVERFLOW, Warning,
};
use crate::color::Rgba;
use crate::cost::ClipRouting;
use crate::draw_plan::{FrameLayout, GlassForm, PackingAsk, choose_packing};
use crate::geometry::Size;
use crate::lines::LineRoutes;
use crate::pack::opaque::{
    FrameOrdering, Run, WARN_DEPTH_SEQUENCE_FULL, WARN_OPAQUE_SPLIT_SKIPPED, frame_ordering,
};
use crate::pack::{Packed, kept_line_count};
use crate::renderer_config::RendererConfig;
use crate::report::FrameReport;
use crate::scene::{Batch, Kind, Scene, kind_index};
use crate::testing::reference::Image;
use crate::warnings::{
    WARN_CLAMPED_UNAVAILABLE, WARN_DEPTH_UNAVAILABLE, WARN_OPAQUE_UNAVAILABLE, WarningLog,
};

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
    /// The stages whose pipelines were made.
    stages: D3dStages,
    depth: Depth,
    /// The runs of the last split frame.
    runs: Vec<Run>,
    /// The routes of the last frame's lines, for the clamped set.
    routes: LineRoutes,
    /// How the last frame was laid out.
    pub(crate) layout: FrameLayout,
}

pub(crate) struct Renderer<O: Output> {
    pub(crate) flow: D3dLoop,
    pub(crate) parts: Parts<O>,
}

impl<O: Output> Renderer<O> {
    /// Makes the output last, so that a build with no bytecode fails before it takes the window.
    /// A stage whose pipelines the device refuses stays off, with a warning, as on Vulkan.
    pub(crate) fn new(
        gpu: Gpu,
        config: &RendererConfig,
        make_output: impl FnOnce(&Gpu) -> Result<O, RenderError>,
    ) -> Result<Renderer<O>, RenderError> {
        let mut pipelines = Pipelines::new(&gpu)?;
        let mut warnings = WarningLog::default();
        let stages = start_stages(&gpu, &mut pipelines, stages_of(config), &mut warnings);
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
                warnings,
                timing,
                idle,
                output,
                stages,
                depth: Depth::default(),
                runs: Vec::new(),
                routes: LineRoutes::new(),
                layout: FrameLayout::Plain,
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
    /// Unlike Vulkan's, the cost has the opaque path as the last frame was laid out.
    pub(crate) fn frame_report(&self, kept: Option<&Scene>) -> Option<FrameReport> {
        let parts = &self.parts;
        let timing = &parts.timing;
        let size = parts.output.size();
        let report = FrameReport::of_kept_frame(
            timing.is_on(),
            timing.render_ns(),
            timing.gpu_ns(),
            None,
            None,
            size,
            (ClipRouting::FragmentTest, GlassForm::Fallback),
        )?;
        let Some(scene) = kept else {
            return Some(report);
        };
        let routing = if parts.stages.clamped {
            ClipRouting::Clamped {
                kept_lines: kept_line_count(parts.ring.layout(), scene),
            }
        } else {
            ClipRouting::FragmentTest
        };
        let ordering = match parts.layout {
            FrameLayout::Plain => None,
            FrameLayout::Runs => Some(FrameOrdering::Runs),
            FrameLayout::Depth => Some(FrameOrdering::Depth),
        };
        Some(FrameReport {
            cost: scene.cost_drawn(size, (routing, GlassForm::Fallback), ordering),
            ..report
        })
    }
}

/// Makes the pipelines of the stages `wanted` asks for. A group the device refuses stays off with
/// a warning, and so does the opaque path without the clamped set it draws its strips with.
fn start_stages(
    gpu: &Gpu,
    pipelines: &mut Pipelines,
    wanted: D3dStages,
    warnings: &mut WarningLog,
) -> D3dStages {
    let mut add = |group, warning| {
        let made = pipelines.add_group(gpu, group).is_ok();
        if !made {
            warnings.note(warning);
        }
        made
    };
    let clamped = wanted.clamped && add(ShaderGroup::Clamped, WARN_CLAMPED_UNAVAILABLE);
    let opaque = wanted.opaque && clamped && add(ShaderGroup::Opaque, WARN_OPAQUE_UNAVAILABLE);
    D3dStages {
        clamped,
        opaque,
        depth: opaque && wanted.depth,
    }
}

/// A side of 0 or past the device's largest texture is `Device(E_INVALIDARG)`.
pub(crate) fn open_offscreen(
    surface: Size,
    device: D3dDevice,
    config: &RendererConfig,
) -> Result<Renderer<Offscreen>, RenderError> {
    let gpu = Gpu::open(device)?;
    let usable = |side: u32| (1..=gpu.max_side()).contains(&side);
    if !usable(surface.w) || !usable(surface.h) {
        return Err(device_error(windows::Win32::Foundation::E_INVALIDARG.0));
    }
    let mut renderer = Renderer::new(gpu, config, |gpu| Offscreen::new(gpu, surface))?;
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
        self.parts.depth.clear_and_release(gpu);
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
        let target = parts
            .output
            .target()
            .cloned()
            .ok_or(RenderError::Unsupported("d3d target"))?;
        let depth = self.depth_view();
        let packed = self.pack(half, depth.is_some())?;
        let parts = &mut *self.parts;
        self.scene.batches_into(&mut parts.batches);
        parts.timing.begin_frame(&parts.gpu);
        let depth = depth.filter(|_| parts.layout == FrameLayout::Depth);
        begin_pass(
            (&parts.gpu, &parts.pipelines),
            &target,
            depth.as_ref(),
            parts.output.size(),
            self.clear,
        );
        let frame = EncodeFrame {
            gpu: &parts.gpu,
            pipelines: &parts.pipelines,
            ring: parts.ring.buffer(),
            arrays: packed.arrays,
            layout: (parts.layout, &parts.runs),
            set: (parts.stages.set(), &parts.routes),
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
    /// The cleared depth buffer when the frame may be drawn with depth. A buffer the device
    /// refuses draws the frame in runs, with a warning.
    fn depth_view(&mut self) -> Option<ID3D11DepthStencilView> {
        let parts = &mut *self.parts;
        if !parts.stages.depth {
            return None;
        }
        let size = parts.output.size();
        match parts.depth.cleared_view(&parts.gpu, size) {
            Ok(view) => Some(view.clone()),
            Err(_) => {
                parts.warnings.note(WARN_DEPTH_UNAVAILABLE);
                None
            }
        }
    }

    /// Packs the scene into `half`, split when the opaque path is on and with depth when
    /// `depth` is, and routes the lines the ring kept for the clamped set.
    fn pack(&mut self, half: usize, depth: bool) -> Result<Packed, RenderError> {
        let parts = &mut *self.parts;
        let (scene, surface) = (self.scene, parts.output.size());
        let ask = PackingAsk {
            sequence_numbers: parts.stages.opaque,
            split: parts.stages.opaque,
            depth,
        };
        let warnings = &mut parts.warnings;
        let packing = choose_packing(ask, || numbers_fit(scene, warnings));
        let packed =
            parts
                .ring
                .pack(&parts.gpu, half, (scene, surface), packing, &mut parts.runs)?;
        parts.layout = FrameLayout::of(&packed);
        if packed.dropped {
            parts.warnings.note(WARN_RING_OVERFLOW);
        }
        if packed.split_skipped {
            parts.warnings.note(WARN_OPAQUE_SPLIT_SKIPPED);
        }
        if parts.stages.clamped {
            let kept = packed.arrays[kind_index(Kind::Line)].1;
            parts.routes.fill(scene, surface, kept);
        }
        Ok(packed)
    }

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

/// Whether `scene`'s paint-order numbers fit the depth values. Counts a warning when not.
fn numbers_fit(scene: &Scene, warnings: &mut WarningLog) -> bool {
    match frame_ordering(scene) {
        FrameOrdering::Depth => true,
        FrameOrdering::Runs => {
            warnings.note(WARN_DEPTH_SEQUENCE_FULL);
            false
        }
    }
}
