//! Vulkan 1.1 implementation of [`Backend`]: one render pass, five
//! instanced pipelines, a per-frame instance ring buffer, the R8 glyph atlas
//! and the RGBA8 color-glyph atlas (made on its first upload), with two
//! frames in flight.

mod atlas_texture;
mod choices;
mod depth;
mod device;
mod flow;
mod frame;
#[cfg(any(test, feature = "glass"))]
mod glass;
#[cfg(not(any(test, feature = "glass")))]
#[path = "no_glass.rs"]
mod glass;
#[cfg(all(test, target_os = "linux"))]
mod headless;
mod lab;
mod occlusion;
mod partial;
mod pictures;
mod pipelines;
mod present_region;
mod present_time;
mod purge;
mod render_backend;
mod retire;
mod select;
mod staging;
mod surface;
mod swapchain;
mod timing;

/// The `ash` whose types [`PlatformSurface`] uses, so a host names `framebind_render::vulkan::ash`
/// and never declares an `ash` of its own.
pub use ash;
use ash::vk;

use self::atlas_texture::AtlasTexture;
use self::choices::{
    BackendChoices, ClampedClipChoice, clamped_plan, clamped_warning, report_routing,
};
use self::depth::{DepthMode, DepthRequest, depth_ignored, probe_depth_mode};
use self::device::Gpu;
pub(crate) use self::device::HostBuffer;
use self::flow::FrameLoop;
use self::frame::Draw;
use self::glass::GlassPass;
use self::lab::{KeptLines, Lab, Retention};
use self::occlusion::{OcclusionPlan, OcclusionQueries, WARN_OCCLUSION_UNAVAILABLE};
use self::partial::{PartialRedraw, WARN_DAMAGE_HISTORY_SHORT, WARN_PARTIAL_UNAVAILABLE};
use self::pictures::{PictureSlots, SlotTexture};
use self::pipelines::{Pipelines, depth_groups_wanted, opaque_make};
use self::retire::PresentFences;
use self::staging::wipe_all_once_idle;
use self::swapchain::{Swapchain, surface_format};
use self::timing::{GpuTimer, TimestampClock, WARN_TIMING_UNAVAILABLE};
use crate::backend::{Backend, FramePacket, FrameStats, Purge, RenderError, Warning};
use crate::color::Rgba;
use crate::cost::ClipRouting;
use crate::draw_plan::FrameLayout;
use crate::frame::{FRAMES_IN_FLIGHT, RING_BYTES};
use crate::geometry::Size;
use crate::lines::LineRoutes;
use crate::pack::opaque::Run;
use crate::pack::{Ring, kept_line_count};
use crate::pipelines::PipelineSet;
use crate::purge::Kept;
use crate::renderer_config::RendererConfig;
use crate::report::FrameReport;
use crate::scene::{Batch, Scene};
use crate::shaders::PictureForm;
use crate::staging::Staging;
use crate::warnings::{WARN_STAGE_NEEDS, WarningLog};

pub use self::surface::{PlatformSurface, RegionOrigin};
pub use crate::backend::{
    MAX_PURGE_PRESENTS, WARN_ACQUIRE_TIMEOUT, WARN_EXTENT_MISMATCH, WARN_FENCE_TIMEOUT,
    WARN_RING_OVERFLOW,
};

/// Reported once when stage 0b is on (it is by default) and the device could not make its pipelines:
/// the backend draws with today's.
const WARN_POSITION_UNAVAILABLE: &str = "PositionPipelinesFailed";
/// Reported once when `ClampedClip` and `PositionCoordinates` are on (both are by default) and
/// the backend drew with today's or the position pipelines instead: the device could not make
/// the clamped pipelines, or stage 0b's own pipelines had failed.
const WARN_CLAMPED_UNAVAILABLE: &str = "ClampedPipelinesFailed";
/// Reported once when the opaque path is on and the device could not make its flat pipeline.
const WARN_OPAQUE_UNAVAILABLE: &str = "OpaquePipelineFailed";
/// Reported when the opaque path is on and the device could not give its depth mode: the probe
/// image, the depth pass, a depth pipeline or the depth images of a swapchain failed. The backend
/// keeps the mode it had, which is runs, and draws no frame with depth. Also reported, once,
/// when the lab asked for depth (`depth=1`) and the device has none: the key is ignored.
const WARN_DEPTH_UNAVAILABLE: &str = "DepthModeFailed";
/// Reported once for a swapchain when a present of it went without a fence, because the pool of
/// present fences was empty or the oldest fence of the swapchain did not signal in time: the
/// swapchain is replaced on the device wait, as without present fences. Also reported once when
/// the device has present fences and the pool could not be made at all: no present carries a
/// fence, and every swapchain is replaced as without them.
const WARN_PRESENT_FENCES_EMPTY: &str = "PresentFencesEmpty";
/// Reported when a replaced swapchain was leaked, not destroyed, because a fence of its presents
/// did not signal within [`WAIT_TIMEOUT_NS`]; the backend's drop then leaks the device too.
const WARN_RETIRED_SWAPCHAIN_LEAK: &str = "RetiredSwapchainLeak";
/// Reported when an image acquired by a frame whose submit failed could not be put back, there
/// was no swapchain to put it back to, or its acquire's semaphore could not be consumed: the loop
/// is poisoned and the host drops the backend,
/// which destroys the semaphore after its idle wait on the assumption that the presentation
/// engine holds nothing then, as for a present without a fence (`Swapchain::destroy`).
const WARN_IMAGE_RELEASE_FAILED: &str = "AcquiredImageReleaseFailed";
/// Upper bound for the fence wait and the image acquire, so that in the
/// common case the render thread gets back to its loop and `stop()` (called
/// from the Android UI thread in surfaceDestroyed) returns well within the
/// ANR limit. This bounds the common case only: some drivers ignore finite
/// acquire timeouts (seen on Android 11, API 30-31) and wait indefinitely,
/// and the `device_wait_idle` calls in `recreate_swapchain`, `Drop`, a purge
/// and the clear of an atlas before it is freed have no timeout at all, so a
/// hung GPU can still block `stop()`.
pub const WAIT_TIMEOUT_NS: u64 = 1_000_000_000;

/// Maps a Vulkan error to the backend's error kinds.
pub(crate) fn vk_err(r: vk::Result) -> RenderError {
    match r {
        vk::Result::ERROR_SURFACE_LOST_KHR => RenderError::SurfaceLost,
        vk::Result::ERROR_OUT_OF_DATE_KHR => RenderError::OutOfDate,
        r => RenderError::Device(r.as_raw()),
    }
}

struct Frame {
    cmd: vk::CommandBuffer,
    image_available: vk::Semaphore,
    in_flight: vk::Fence,
    staging: Staging<HostBuffer>,
}

/// The Vulkan [`Backend`]: draws scenes into a platform's window. Made with
/// [`VulkanBackend::new`] from the host's [`PlatformSurface`]; one per surface. It may move to
/// the render thread (it is `Send`) but is used from one thread at a time. Dropping it waits
/// for the GPU to go idle; when that wait fails other than by a lost device, a submission may
/// still run, and the drop leaks its GPU objects instead of
/// destroying them. Where the device has present fences, the drop then waits for every present
/// fence, each for at most `WAIT_TIMEOUT_NS` (it stops at the first that times out, so at most
/// one wait ends in a timeout, but up to `MAX_PRESENT_FENCES` waits can each take that long):
/// one that does not signal, or a swapchain leaked earlier, leaks the objects too, after the
/// glyph atlases and the picture textures are cleared and the ring and staging are wiped (the
/// device is idle). An atlas
/// clear whose own idle wait fails other than by a lost device leaks them as well.
/// The leaked swapchain and surface stay attached to the window, so a new backend on the same
/// window may then fail with `ERROR_NATIVE_WINDOW_IN_USE_KHR` (how Android's loader counts the
/// window is not confirmed).
pub struct VulkanBackend {
    gpu: Gpu,
    format: vk::SurfaceFormatKHR,
    pipelines: Pipelines,
    /// Which pipelines draw the kinds that have a position variant. Today's, unless the config
    /// turned stage 0b on and its pipelines were made; the clamped set, when it also turned
    /// stage 1 on and those were made.
    pipeline_set: PipelineSet,
    swapchain: Option<Swapchain>,
    /// The fence pool and the queue of replaced swapchains; `None` unless the device has present
    /// fences ([`Gpu::present_fences`]) and the pool could be made. With `None` every present
    /// and every replace is what it was before present fences existed.
    present_fences: Option<PresentFences<Swapchain>>,
    command_pool: vk::CommandPool,
    frames: Vec<Frame>,
    ring_buffer: HostBuffer,
    ring: Ring,
    atlas: Option<AtlasTexture>,
    /// The color-glyph atlas; `None` until its upload stream starts.
    color_atlas: Option<AtlasTexture>,
    /// The picture slots: a texture of its own for each, the plan that checks their steps, the
    /// textures waiting for their frame's fence and the free descriptor sets (see [`pictures`]).
    pictures: PictureSlots<SlotTexture>,
    /// The fence, acquire and present state, and the uploads not yet recorded.
    flow: FrameLoop,
    size: Size,
    kept: Kept,
    /// Reused by every frame's recording.
    batches: Vec<Batch>,
    /// The route of each line of the frame being recorded, while the clamped set exists;
    /// reused by every frame (`route_lines`).
    line_routes: LineRoutes,
    warnings: WarningLog,
    /// The timestamp pool; `None` unless the backend was told to measure and the device can
    /// give times (see the module's docs).
    timing: Option<GpuTimer>,
    /// The occlusion query pool of the report's hidden pixels; `None` unless the frame report is
    /// on and the device draws with depth (see [`occlusion`]).
    occlusion: Option<OcclusionQueries>,
    /// Whether [`VulkanBackend::frame_report`] makes a report (the config's
    /// `wants_frame_report`).
    report_on: bool,
    /// CPU time of the last submitted frame's record and submit, in nanoseconds. Written on
    /// every submit (the clock was already read for `FrameStats`); read only for a report.
    last_render_ns: u64,
    /// The lab (replay mode and the readback check); `None` unless the config allowed the lab
    /// override and asked for replay passes (and the device can give GPU time) or for a readback
    /// check. See [`lab`].
    lab: Option<Lab>,
    /// A lab whose frame failed with the GPU possibly still using its objects (the wait
    /// failed and the device could not be waited idle). The drop destroys it after its own idle
    /// wait, before the command pool. Replay is off while this is set.
    stranded_lab: Option<Lab>,
    /// The lines an ended lab had due and not yet taken, moved here when it ended.
    kept_lines: KeptLines,
    /// The lab's retention check; `None` unless the config allowed the lab override and asked
    /// for it. With `None` the swapchain has the usage it always had and no frame changes. See
    /// [`lab`].
    retention: Option<Retention>,
    /// Partial redraw: the damage tracker and the render pass that loads; `None` unless
    /// [`partial::partial_redraw_choice`] asked for it and the pass could be made. With `None`
    /// no instance is hashed and a frame records the commands it always did. See [`partial`].
    partial: Option<PartialRedraw>,
    /// Whether the packer writes paint-order numbers into the instances (the opaque path's depth
    /// test reads them): [`crate::pack::opaque::opaque_path_choice`] asked for it and
    /// [`Self::start_opaque_path`] started the path. It is also the answer to whether the path
    /// is on at all, because the numbering, the splitting and the pipelines are one choice.
    /// False leaves every instance, push constant and command as it always was.
    sequence_numbers: bool,
    /// How the opaque path keeps paint order, made once per device by
    /// [`Self::start_opaque_path`]: runs until the path is on and the device has depth
    /// ([`depth::depth_mode`]), when the swapchain's depth images and the depth pipelines exist.
    depth_mode: DepthMode,
    /// How the packer laid out the frame being recorded ([`FrameLayout::of`]), set by
    /// every `write_instances` and read by everything that draws the frame: the render pass, the
    /// damage plan, the batches and the lab's passes. Plain until a frame is packed split.
    frame_layout: FrameLayout,
    /// The runs of the frame being recorded when it is packed split; reused by every frame
    /// (`write_instances`). Read only while `frame_layout` is not plain.
    runs: Vec<Run>,
    /// `IdentityUnavailable` was counted for a depth frame a live readback check cannot draw
    /// (`run_lab_passes`): it is counted once.
    depth_skip_noted: bool,
    /// `ReplayUnavailable` was counted for a frame replay skipped for its layout
    /// (`run_lab_passes`): it is counted once. A defensive count: the lab is made after the depth
    /// mode is chosen, so replay draws every depth frame.
    replay_skip_noted: bool,
    /// The present number and the window's timestamp state ([`present_time::PresentTimeState`]).
    present_times: present_time::PresentTimeState,
    /// The corner the surface's present regions are read from, copied from
    /// [`PlatformSurface::region_origin`] at start: the backend keeps nothing else of the surface.
    region_origin: RegionOrigin,
    /// The glass pass: its images, its pipelines and the plan of the frame being recorded; nothing of it
    /// is made before a frame has glass. See [`glass`].
    glass: GlassPass,
    /// Tests: copies each frame out of its image.
    #[cfg(all(test, target_os = "linux"))]
    capture: Option<headless::Capture>,
}

impl VulkanBackend {
    /// Creates the backend for the window of `surface`, at `size`, with what the app asked of
    /// the renderer.
    ///
    /// - With [`RendererConfig::wants_frame_report`], the backend measures the GPU time of each
    ///   frame where the device can give one ([`VulkanBackend::last_gpu_ns`]).
    /// - With `RendererStage::PositionCoordinates` on (its state is Default, so on unless the app
    ///   chose `StageChoice::Off`), it draws the quad, shadow, glyph and
    ///   colour-glyph kinds with the position variants of their shaders. If the device cannot
    ///   make those pipelines, the backend keeps drawing with today's and counts one
    ///   `PositionPipelinesFailed` warning; the surface still starts.
    /// - With `RendererStage::ClampedClip` and `PositionCoordinates` on, it draws the same four
    ///   kinds with the clamped variants, which apply the clip in the vertex stage and have no
    ///   clip test in the fragment stage. If the device cannot make those pipelines, or stage
    ///   0b's own failed, the backend keeps drawing with the pipelines it had and counts one
    ///   `ClampedPipelinesFailed` warning.
    /// - With `PositionCoordinates` off, `RendererStage::ClampedClip` is ignored and the backend
    ///   draws as it would with the stage off. It counts one `RendererStageNeeds` warning only
    ///   when the app chose the stage `On`; at its default the stage follows stage 0b out
    ///   without a warning.
    /// - With `RendererStage::OpaquePath` on (its state is Default, so on unless the app chose
    ///   `StageChoice::Off`) with `ClampedClip` and `PositionCoordinates`, and the clamped
    ///   pipelines in use, it makes the flat pipeline, chooses the depth mode from what the
    ///   device reports (depth where the device has a lazily allocated memory type and D16 as a
    ///   depth attachment, runs elsewhere, with no warning; or as the lab's `depth` choice says)
    ///   and numbers the instances in paint order. With `ClampedClip` or `PositionCoordinates`
    ///   opted out it does none of that and counts one `RendererStageNeeds` warning, at its
    ///   default and chosen `On` alike. If the device could not make the clamped pipelines, it
    ///   does none of that and counts nothing beyond stage 1's own warning.
    /// - With `RendererStage::PresentTiming` on (its state is Default, so on unless the app chose
    ///   `StageChoice::Off`), it asks for `VK_GOOGLE_display_timing`, and a frame the host
    ///   sent a wanted time with ([`Backend::draw_at`]) presents with that time when the device
    ///   lists the extension. A device without it, and a frame without a time, present as
    ///   before.
    /// - With [`RendererConfig::with_incremental_present`] on, the lab override allowed and
    ///   `RendererStage::PartialRedraw` on, it asks for `VK_KHR_incremental_present` and a
    ///   present chains the frame's rectangles when the device lists the extension. With the
    ///   stage not on it asks for nothing and counts one `RendererStageNeeds` warning.
    ///
    /// `RendererConfig::new()` makes no choice: every stage follows its state, so stages 0b, 1
    /// and 2 draw and partial redraw stays off.
    ///
    /// The surface is borrowed only while the backend starts: it gives the instance extensions,
    /// makes the Vulkan surface once ([`PlatformSurface::create`]) and gives the corner present
    /// regions are read from ([`PlatformSurface::region_origin`]), which the backend copies.
    ///
    /// # Safety
    /// The window of `surface` stays alive until the returned backend is dropped.
    pub unsafe fn new(
        surface: &dyn PlatformSurface,
        size: Size,
        config: &RendererConfig,
    ) -> Result<Self, RenderError> {
        let create_surface = |entry: &ash::Entry, instance: &ash::Instance| {
            // SAFETY: `Gpu::new` passes the instance it made from `entry` with every name of
            // `surface.instance_extensions()` enabled, which is `create`'s duty.
            unsafe { surface.create(entry, instance) }
        };
        // Asked before the device exists: the device extension of an incremental present is
        // enabled only when its own choice says so (the lab's `present` key with partial redraw
        // on), and precise occlusion queries only with the frame report on, the one reader of
        // occlusion queries.
        let partial_redraw = partial::partial_redraw_choice(config);
        let incremental_present = partial::incremental_present_choice(config);
        let report_on = config.wants_frame_report();
        let choices = BackendChoices::of(config);
        // SAFETY: `create` returns a surface of the instance it is given (`PlatformSurface`'s
        // own contract), and its window outlives the backend (caller contract).
        let gpu = unsafe {
            Gpu::new(
                surface.instance_extensions(),
                incremental_present,
                choices.present_timing,
                report_on,
                create_surface,
            )
        }?;
        // SAFETY: `gpu` is freshly created and valid.
        let mut backend = unsafe {
            Self::from_gpu(
                gpu,
                size,
                (choices.measure_gpu_time, choices.picture_form),
                surface.region_origin(),
            )
        }?;
        backend.report_on = choices.frame_report;
        // SAFETY: `from_gpu` returned, so the device is valid.
        unsafe { backend.glass.start(&backend.gpu, &mut backend.warnings) };
        if partial::incremental_present_needs_partial_redraw(config) {
            backend.warn(WARN_STAGE_NEEDS);
        }
        if choices.position_pipelines {
            // SAFETY: `from_gpu` ran `init`, so the pipelines and the device exist, and the
            // backend has recorded no command buffer since.
            if unsafe { backend.use_position_pipelines() }.is_err() {
                backend.warn(WARN_POSITION_UNAVAILABLE);
            }
        }
        // SAFETY: `from_gpu` ran `init`, and the backend has recorded no command buffer since.
        unsafe { backend.start_clamped_clip(&choices) };
        // SAFETY: `from_gpu` ran `init`, so the device and the swapchain's format exist, and the
        // backend has recorded no command buffer since. Before the lab: the partial check needs
        // to know whether the stage is on.
        unsafe { backend.start_partial_redraw(partial_redraw) };
        // SAFETY: as above: `init` ran, stage 1 was started above (the path reads which set is
        // in use), and no command buffer is being recorded. Before the lab: the lab has a depth
        // pass, and its rotation images a depth half, only in the depth mode this chooses.
        unsafe { backend.start_opaque_path(config) };
        // SAFETY: as above, and the depth mode is chosen (the pool exists only in depth mode).
        unsafe { backend.start_occlusion() };
        // SAFETY: as above, and the command pool and the pipelines exist.
        unsafe { backend.start_lab_features(choices.replay_passes, choices.identity) };
        // SAFETY: as above: `init` ran, and no command buffer is being recorded.
        unsafe { backend.start_retention(choices.retain) };
        // SAFETY: as above, and the lab was made.
        unsafe { backend.start_partial_check() };
        Ok(backend)
    }

    /// With `measure_gpu_time`, writes two timestamps per frame when the device can give times;
    /// draws pictures in `picture_form`. `region_origin` is the surface's answer
    /// ([`PlatformSurface::region_origin`]), a parameter so that no backend starts without it.
    ///
    /// # Safety
    /// `gpu` must be valid.
    unsafe fn from_gpu(
        gpu: Gpu,
        size: Size,
        (measure_gpu_time, picture_form): (bool, PictureForm),
        region_origin: RegionOrigin,
    ) -> Result<Self, RenderError> {
        let clock = TimestampClock::for_device(
            measure_gpu_time,
            gpu.timestamp_valid_bits,
            gpu.timestamp_period_ns,
        );
        let mut b = Self {
            gpu,
            format: vk::SurfaceFormatKHR::default(),
            pipelines: Pipelines::null(),
            pipeline_set: PipelineSet::Interpolated,
            swapchain: None,
            present_fences: None,
            command_pool: vk::CommandPool::null(),
            frames: Vec::new(),
            ring_buffer: HostBuffer::null(),
            ring: Ring::new(RING_BYTES, FRAMES_IN_FLIGHT),
            atlas: None,
            color_atlas: None,
            pictures: PictureSlots::new(picture_form),
            flow: FrameLoop::default(),
            size,
            kept: Kept::default(),
            batches: Vec::new(),
            line_routes: LineRoutes::new(),
            warnings: WarningLog::default(),
            timing: None,
            occlusion: None,
            report_on: false,
            last_render_ns: 0,
            lab: None,
            stranded_lab: None,
            kept_lines: KeptLines::default(),
            retention: None,
            partial: None,
            sequence_numbers: false,
            depth_mode: DepthMode::Runs,
            frame_layout: FrameLayout::Plain,
            runs: Vec::new(),
            depth_skip_noted: false,
            replay_skip_noted: false,
            present_times: present_time::PresentTimeState::default(),
            region_origin,
            glass: GlassPass::new(),
            #[cfg(all(test, target_os = "linux"))]
            capture: None,
        };
        // SAFETY: valid device; on error `b` is dropped and `Drop` destroys
        // whatever was made (null handles are ignored).
        unsafe { b.init(clock) }?;
        Ok(b)
    }

    /// # Safety
    /// `self.gpu` must be valid and nothing else created yet; `clock` is `Some` only when the
    /// draw queue family has valid timestamp bits.
    unsafe fn init(&mut self, clock: Option<TimestampClock>) -> Result<(), RenderError> {
        // SAFETY (whole body): create infos outlive each call; the device is valid.
        unsafe {
            self.format = surface_format(&self.gpu)?;
            let d = &self.gpu.device;
            self.pipelines = Pipelines::new(d, self.format.format, self.pictures.form())?;
            let pool = vk::CommandPoolCreateInfo::default()
                .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                .queue_family_index(self.gpu.queue_family);
            self.command_pool = d.create_command_pool(&pool, None).map_err(vk_err)?;
            let alloc = vk::CommandBufferAllocateInfo::default()
                .command_pool(self.command_pool)
                .level(vk::CommandBufferLevel::PRIMARY)
                .command_buffer_count(FRAMES_IN_FLIGHT);
            for cmd in d.allocate_command_buffers(&alloc).map_err(vk_err)? {
                self.frames.push(Frame {
                    cmd,
                    image_available: vk::Semaphore::null(),
                    in_flight: vk::Fence::null(),
                    staging: Staging::default(),
                });
                let f = self.frames.last_mut().expect("just pushed");
                f.image_available = d
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .map_err(vk_err)?;
                // Signalled so the first wait on each frame returns at once.
                let fence = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
                f.in_flight = d.create_fence(&fence, None).map_err(vk_err)?;
            }
            self.ring_buffer =
                HostBuffer::new(&self.gpu, RING_BYTES, vk::BufferUsageFlags::VERTEX_BUFFER)?;
            if self.gpu.present_fences() {
                // SAFETY: the device is valid and was made with the extension, since `Gpu` holds
                // the extension's loader only then.
                self.present_fences = retire::create_pool(d);
                if self.present_fences.is_none() {
                    // `warnings` is borrowed apart from `d`, which the timer below still uses.
                    self.warnings.note(WARN_PRESENT_FENCES_EMPTY);
                }
            }
            if let Some(clock) = clock {
                self.timing = GpuTimer::new(d, clock);
                if self.timing.is_none() {
                    self.warn(WARN_TIMING_UNAVAILABLE);
                }
            }
            self.start_pictures()?;
            self.recreate_swapchain()
        }
    }

    /// Draws the kinds that have a position variant (stage 0b) with the variants from the next
    /// frame on. This is the only place that chooses [`PipelineSet::Position`]: it makes the
    /// set first and chooses it only when that succeeded, so a frame never draws with a null
    /// pipeline. On an error the backend keeps drawing with today's pipelines.
    ///
    /// # Safety
    /// `init` has run (the pipelines and the device exist), and no command buffer that was
    /// recorded before this call is still being recorded (`create_position_set` only adds
    /// pipelines, so one that is pending on the GPU is fine).
    unsafe fn use_position_pipelines(&mut self) -> Result<(), RenderError> {
        // SAFETY: `init` made the pipelines on this device (caller); the call only adds
        // pipelines, so nothing recorded earlier changes.
        unsafe { self.pipelines.create_position_set(&self.gpu.device) }?;
        self.choose_pipeline_set(PipelineSet::Position);
        Ok(())
    }

    /// Draws the kinds that have variants with `set` from the next frame on. The pipelines of
    /// another set round their coordinates differently, so the images hold pixels the damage
    /// hashes no longer describe: partial redraw forgets them, and the next frame is full
    /// damage. The one place that chooses a set once the backend is made.
    fn choose_pipeline_set(&mut self, set: PipelineSet) {
        self.pipeline_set = set;
        if let Some(partial) = self.partial.as_mut() {
            partial.purge();
        }
    }

    /// Makes the clamped pipeline set when the backend will draw with it (stage 1 on and stage
    /// 0b's pipelines in use) or the readback check asks for it, and draws with it from the next
    /// frame on in the first case (`clamped_plan`). Counts one `RendererStageNeeds` warning when
    /// the app chose stage 1 `On` without stage 0b, and one `ClampedPipelinesFailed` warning when stage 1 is
    /// on with stage 0b and the backend keeps drawing with the pipelines it had
    /// (`clamped_warning`). Nothing is made when neither asks for the set.
    ///
    /// # Safety
    /// `init` has run (the pipelines and the device exist), and no command buffer that was
    /// recorded before this call is still being recorded.
    unsafe fn start_clamped_clip(&mut self, choices: &BackendChoices) {
        if choices.clamped_clip == ClampedClipChoice::WithoutPosition {
            self.warn(WARN_STAGE_NEEDS);
        }
        let plan = clamped_plan(
            choices.clamped_clip,
            choices.identity,
            self.pipeline_set == PipelineSet::Position,
        );
        let made = plan.make && {
            // SAFETY: this function's contract.
            unsafe { self.make_clamped_pipelines(plan.draw) }.is_ok()
        };
        if clamped_warning(choices.clamped_clip, plan, made) {
            self.warn(WARN_CLAMPED_UNAVAILABLE);
        }
    }

    /// Makes the clamped set and, with `draw`, chooses [`PipelineSet::Clamped`] for the frames
    /// from now on. This is the only place that chooses it: it chooses only after the set was
    /// made, so a frame never draws with a null pipeline. On an error the backend keeps the set
    /// it had.
    ///
    /// # Safety
    /// As [`Self::use_position_pipelines`].
    unsafe fn make_clamped_pipelines(&mut self, draw: bool) -> Result<(), RenderError> {
        // SAFETY: `init` made the pipelines on this device (caller); the call only adds
        // pipelines, so nothing recorded earlier changes.
        unsafe { self.pipelines.create_clamped_set(&self.gpu.device) }?;
        if draw {
            self.choose_pipeline_set(PipelineSet::Clamped);
        }
        Ok(())
    }

    /// Starts the opaque path when `config` chose it and the backend draws with stage 1's
    /// clamped set (`opaque_path_started`). The path is one choice: numbering the instances, the
    /// flat pipeline and the depth mode are all on or all off, so a path that does not start
    /// leaves every frame as it was. With the stage on and stage 1 or 0b off, counts one
    /// `RendererStageNeeds` warning. With it started, the colour-only pass's flat pipeline is
    /// made (counting one `OpaquePipelineFailed` warning, and numbering nothing, when the device
    /// cannot), then the depth mode is chosen once ([`Self::start_depth_mode`]).
    ///
    /// # Safety
    /// As [`Self::use_position_pipelines`], and [`Self::start_clamped_clip`] has run, since the
    /// path reads which pipeline set is in use.
    unsafe fn start_opaque_path(&mut self, config: &RendererConfig) {
        if choices::opaque_stage_needs_clamped_clip(config) {
            self.warn(WARN_STAGE_NEEDS);
        }
        let clamped_in_use = self.pipeline_set == PipelineSet::Clamped;
        let started = choices::opaque_path_started(
            crate::pack::opaque::opaque_path_choice(config),
            clamped_in_use,
        );
        self.sequence_numbers = started;
        // The depth mode is chosen below, after `opaque_runs`, which `runs` alone decides.
        const DEPTH_MODE_NOT_CHOSEN: bool = false;
        if !opaque_make(started, DEPTH_MODE_NOT_CHOSEN).runs {
            return;
        }
        // SAFETY: `init` made the pipelines on this device (caller); the call only adds a
        // pipeline, so nothing recorded earlier changes.
        if unsafe { self.pipelines.create_opaque_runs(&self.gpu.device) }.is_err() {
            self.warn(WARN_OPAQUE_UNAVAILABLE);
            self.sequence_numbers = false;
        }
        // SAFETY: this function's contract.
        unsafe { self.start_depth_mode(choices::depth_request(config)) };
    }

    /// Chooses the depth mode once for the device ([`probe_depth_mode`]). In depth mode, and only
    /// with `opaque_runs` made ([`depth_groups_wanted`]), it makes the depth pass and its
    /// pipelines and the depth images of the swapchain `init` made; otherwise the mode stays
    /// runs. Counts one `DepthModeFailed` warning when the device cannot give what it chose.
    ///
    /// # Safety
    /// As [`Self::use_position_pipelines`].
    unsafe fn start_depth_mode(&mut self, request: DepthRequest) {
        // Without `opaque_runs` the depth groups are not made, so the probe's image is not made
        // either.
        if !self.pipelines.has_opaque_runs() {
            return;
        }
        let extent = self.swapchain.as_ref().map_or(
            vk::Extent2D {
                width: self.size.w.max(1),
                height: self.size.h.max(1),
            },
            |sc| sc.extent,
        );
        // SAFETY: `init` made the device (caller); the probe's image is destroyed in the call.
        let mode = match unsafe { probe_depth_mode(&self.gpu, extent, request) } {
            Ok(mode) => mode,
            Err(_) => {
                self.warn(WARN_DEPTH_UNAVAILABLE);
                return;
            }
        };
        // `depth=1` on a device without depth: the key is ignored and counted, and the mode is
        // runs, which makes no depth group below.
        if depth_ignored(request, mode) {
            self.warn(WARN_DEPTH_UNAVAILABLE);
        }
        let make = opaque_make(true, mode.is_depth());
        if !depth_groups_wanted(make, self.pipelines.has_opaque_runs()) {
            return;
        }
        // SAFETY: `init` made the pipelines and the colour-only pass on this device (caller),
        // in `self.format`; the call only adds a pass and pipelines, so nothing recorded earlier
        // changes.
        let groups = unsafe {
            self.pipelines
                .create_depth_groups(&self.gpu.device, self.format.format)
        };
        if groups.is_err() {
            self.warn(WARN_DEPTH_UNAVAILABLE);
            return;
        }
        self.depth_mode = mode;
        self.make_depth_targets();
    }

    /// Makes the occlusion query pool when the frame report is on and the device draws with depth
    /// ([`OcclusionPlan::for_device`]); counts one `OcclusionPoolFailed` warning when the device
    /// cannot make it, and draws without it. With the report off nothing is made.
    ///
    /// # Safety
    /// `init` ran and [`Self::start_opaque_path`] chose the depth mode; no command buffer that
    /// uses the pool has been recorded.
    unsafe fn start_occlusion(&mut self) {
        let precise = self.gpu.occlusion_precise;
        let Some(plan) = OcclusionPlan::for_device(self.report_on, self.uses_depth(), precise)
        else {
            return;
        };
        // SAFETY: the device is valid (`init` ran) and was made with `occlusionQueryPrecise`
        // exactly when `gpu.occlusion_precise` says so, which `plan` follows.
        self.occlusion = unsafe { OcclusionQueries::new(&self.gpu.device, plan) };
        if self.occlusion.is_none() {
            self.warn(WARN_OCCLUSION_UNAVAILABLE);
        }
    }

    /// Makes the depth images of the current swapchain when the mode is depth, and does nothing
    /// otherwise or when it has them. On an error the mode becomes runs and the backend counts
    /// one `DepthModeFailed` warning: the pipelines stay made and unused. A new swapchain calls
    /// this too (`recreate_swapchain`), so every swapchain has its depth images from the start.
    fn make_depth_targets(&mut self) {
        let DepthMode::Depth { memory_type } = self.depth_mode else {
            return;
        };
        let Some(sc) = self.swapchain.as_mut() else {
            return;
        };
        // SAFETY: the mode is depth only after `create_depth_groups` made the depth pass on
        // this device, for `self.format`; `memory_type` came from `depth_mode`, which only
        // names a lazily allocated type (and `DepthTargets` checks again). No command is
        // recorded against this swapchain's framebuffers: the call only adds the depth ones.
        let made = unsafe { sc.add_depth(&self.gpu, self.pipelines.depth_pass(), memory_type) };
        if made.is_err() {
            self.depth_mode = DepthMode::Runs;
            self.warn(WARN_DEPTH_UNAVAILABLE);
        }
    }

    /// Whether the opaque path keeps paint order by depth on this device: the path is on, the
    /// device has a lazily allocated memory type for a transient D16 image and D16 as a depth
    /// attachment, and nothing failed since. The statistics line logs it as `depth=1|0`.
    pub fn uses_depth(&self) -> bool {
        self.depth_mode.is_depth() && self.pipelines.has_depth_groups()
    }

    /// Whether the device was made with `occlusionQueryPrecise` enabled: the frame report is on
    /// and the device lists the feature. Only then is [`FrameReport::hidden_pixels`] an exact
    /// count; without it the query tells zero from non-zero. The statistics line logs it as
    /// `occlusion_precise=1|0`.
    pub fn occlusion_precise(&self) -> bool {
        self.gpu.occlusion_precise
    }

    /// The Vulkan version in use as `(major, minor)`: the newest the phone and
    /// this backend both support, never below 1.1.
    pub fn vulkan_version(&self) -> (u32, u32) {
        let v = self.gpu.api_version;
        (vk::api_version_major(v), vk::api_version_minor(v))
    }

    /// Whether the device in use is a CPU that draws in software (Mesa's `lavapipe`), which the
    /// backend takes only when no other device can present to the surface.
    pub fn is_cpu_device(&self) -> bool {
        self.gpu.is_cpu
    }

    /// The GPU's name as the driver reports it, made safe for a `key=value` log line: it ends
    /// at the first NUL and is cut at 64 bytes; a space becomes `_`; `=` and every other byte
    /// that is not printable ASCII becomes `?`. A hardware name, not user data.
    pub fn device_name(&self) -> &str {
        self.gpu.device_name.as_str()
    }

    /// The driver's version as the driver reports it (`VkPhysicalDeviceProperties::driverVersion`).
    /// Its encoding is the vendor's own, so a log prints it as a raw number.
    pub fn driver_version(&self) -> u32 {
        self.gpu.driver_version
    }

    /// The GPU time of the frame whose timestamps were read last, in nanoseconds: from the
    /// start of its command buffer to the end of its render pass. A frame's result is read when
    /// its slot is recorded again, so this is the frame drawn two draws before the latest (one
    /// per frame in flight). `None` when the backend does not measure, when the device cannot
    /// give times (no valid timestamp bits, or a tick period that is not positive), and before
    /// the first result is read. A result that is not ready leaves the last number as it was,
    /// and is never read as 0. The span starts when the command buffer starts, and the submit
    /// makes it wait for the swapchain image only at the colour attachment output stage, so
    /// the time the GPU waits for the image can fall inside it.
    pub fn last_gpu_ns(&self) -> Option<u64> {
        self.timing.as_ref().and_then(GpuTimer::last_ns)
    }

    /// The backend's part of a [`FrameReport`], or `None` when the config did not ask for the
    /// report (`RendererConfig::wants_frame_report`): then this is one branch and nothing is
    /// computed. The numbers are the latest the backend has, and not all of one frame:
    /// `render_ns` is the last submitted frame's CPU time to record and submit, `gpu_ns` is
    /// [`VulkanBackend::last_gpu_ns`] (two draws behind), and `cost` is the cost of the kept
    /// scene on the swapchain's extent as the backend draws it: [`Scene::cost`] while the
    /// clamped set does not draw, and the clamped pricing of [`Scene::cost_for`] while it does,
    /// an `O(instances)` walk that allocates nothing. Under the clamped set the draws count the
    /// runs of lines of one route for the lines the ring keeps when its slice exists (on a
    /// frame with no slice the pack keeps none, and this counts the lines `fit` keeps).
    /// The kept scene is the last one handed over, so after a skipped frame (its fence or
    /// image did not come in time) it is a scene that was not drawn, while `render_ns` and
    /// `gpu_ns` stay as they were. `hidden_pixels` is the number of the last depth frame sampled
    /// (once a second) whose occlusion query was read, or `None` when that number is old or
    /// unknown ([`FrameReport::hidden_pixels`]).
    /// `ui_ns` is 0: the host sets it.
    pub fn frame_report(&self) -> Option<FrameReport> {
        let kept = self.kept.last.as_ref().map(|(scene, _)| scene);
        let report = FrameReport::of_kept_frame(
            self.report_on,
            self.last_render_ns,
            self.last_gpu_ns(),
            kept,
            self.swapchain_extent(),
            self.size,
            (self.cost_routing(kept), self.glass.form()),
        )?;
        Some(FrameReport {
            glass_gpu_ns: self.glass.last_gpu_ns(),
            replay_median_ns: self.lab.as_ref().and_then(Lab::median_ns),
            damage_pixels: partial::damage_pixels_of(self.partial.as_ref()),
            hidden_pixels: self.hidden_pixels(),
            ..report
        })
    }

    /// The report's hidden pixels: the last sampled depth frame's, while the device still draws
    /// with depth (a swapchain that lost its depth images leaves runs mode, which has no pass B).
    fn hidden_pixels(&self) -> Option<u64> {
        let occlusion = self.occlusion.as_ref().filter(|_| self.uses_depth())?;
        occlusion.last_hidden()
    }

    /// How the report prices `kept` (`report_routing`). With the report off nothing is
    /// computed, and the ring is read only while the clamped set draws.
    fn cost_routing(&self, kept: Option<&Scene>) -> ClipRouting {
        // `report_routing` decides; this test only keeps the ring unread when it is not needed.
        let clamped = self.report_on && self.pipeline_set == PipelineSet::Clamped;
        let kept_lines = kept
            .filter(|_| clamped)
            .map(|scene| kept_line_count(&self.ring, scene));
        report_routing(self.pipeline_set, kept_lines)
    }

    /// The line of replay mode's numbers that is due, once: `replay passes=<R> frames=20
    /// median_ns=<n> p10_ns=<n> p90_ns=<n> surface_px=<n>`, made when the window of the last 20
    /// lab frames is full and again after every 20 frames. Fixed keys and numbers only; the
    /// text is the only allocation of this call, and a lab frame itself allocates nothing on
    /// the Rust heap after the first, which looks up the image's memory type. `None` when replay
    /// is off or no line is due. The caller logs it.
    pub fn take_replay_line(&mut self) -> Option<String> {
        self.kept_lines.take_replay_line(self.lab.as_mut())
    }

    /// The line of the lab's readback check that is due, once: `identity stage=<name>
    /// differing_pixels=<n> max_channel_delta=<d> pixels=<n> pass=<0|1>` (for `identity=partial`
    /// `identity stage=partial differing=<n> pixels=<n> pass=<0|1>`, and for `identity=opaque`
    /// `identity stage=opaque order=<depth|runs> differing_pixels=<n> max_channel_delta=<d>
    /// pixels=<n> pass=<0|1>`), from the latest check frame. There is one line for each
    /// comparison the frame made: one, or two for `identity=opaque` with the depth comparison,
    /// in one string separated by `\n`. The caller logs the string in one call, which logcat
    /// prints as two lines. A check frame is drawn with each frame drawn, and a
    /// redraw is one too, so a verdict not yet taken is replaced by the next frame's, except that
    /// a failing one is kept over a passing one. Fixed keys and numbers only (never a pixel, a
    /// hash or a position); the text is the only allocation of this call. `None` when the check
    /// is off or no line is due. The caller logs it, once for each wake of its render thread.
    pub fn take_identity_line(&mut self) -> Option<String> {
        self.kept_lines.take_identity_line(self.lab.as_mut())
    }

    /// The line of the lab's retention check that is due, once: `retention images=<n>
    /// usage=<flags> kept=<0|1|unknown> differing=<n>` for the byte check (`images` is the
    /// swapchain's image count, `usage` the surface's `supportedUsageFlags` as a number, and
    /// `differing` the pixels that differ from the marker, 0 when nothing was compared), or
    /// `retention look images=<n> usage=<flags> frames=<n>` for the look check (`frames=unknown
    /// reason=<word>` when it did not finish). One line for
    /// each swapchain the check ran on. Fixed keys and numbers only (never a pixel); the text is
    /// the only allocation of this call. `None` when the check is off or no line is due. The
    /// caller logs it, once for each wake of its render thread.
    pub fn take_retention_line(&mut self) -> Option<String> {
        self.retention.as_mut().and_then(Retention::take_line)
    }

    /// Non-fatal conditions due for a report since the last call, with how often each happened
    /// since its previous report: a kind is reported the first time it happens, then at most
    /// once every 600 frames, draws and redraws alike (about 10 s at 60 fps). The kinds are
    /// [`WARN_RING_OVERFLOW`], [`WARN_FENCE_TIMEOUT`], [`WARN_ACQUIRE_TIMEOUT`],
    /// [`WARN_EXTENT_MISMATCH`], and the atlas upload kinds `AtlasRegionBeforeResize` (a region
    /// or a clear before any resize of its atlas),
    /// `AtlasRegionInvalid` (a region outside its atlas or of the wrong length),
    /// `AtlasResizeInvalid` (a side of 0 or past the device's largest texture) and
    /// `TimestampPoolFailed` (the timestamp pool could not be made: no GPU time is measured),
    /// `OcclusionPoolFailed` (the report is on, the device draws with depth and the occlusion
    /// query pool could not be made: no hidden pixels are measured) and
    /// `PositionPipelinesFailed` (the app turned stage 0b on and the device could not make its
    /// pipelines: the backend draws with today's), `RendererStageNeeds` (the app chose
    /// `RendererStage::ClampedClip` `On` with `PositionCoordinates` opted out, or
    /// `RendererStage::OpaquePath` is on, at its default or chosen `On`, while stage 1 or stage
    /// 0b is opted out, or incremental present was asked for with the lab override but without
    /// `RendererStage::PartialRedraw`: it is not used),
    /// `ClampedPipelinesFailed` (both are on and the device could not make the clamped
    /// pipelines, or stage 0b's had failed: the backend keeps drawing with the pipelines it
    /// had), `ReplayUnavailable` (replay was asked for
    /// and the device gives no GPU time, or the lab's objects could not be made: no replay)
    /// and `ReplayFailed` (a replay frame failed: replay is off from then on; the user's frame
    /// was drawn), `IdentityUnavailable` (the readback check was asked for and the position
    /// pipelines (for `clamp`, also the clamped ones) or the lab's objects could not be made, or
    /// `partial` was asked for with the stage off, or `opaque` was asked for (it has no
    /// readback), or the swapchain could not be made again for
    /// it, or has more images than the rotation holds: no check; also once for the first depth
    /// frame drawn while a readback check is live, which it cannot draw) and `IdentityFailed` (a check
    /// frame failed: the lab is off from then on, and so is replay; the user's frame was drawn)
    /// and `IdentityRotation` (`identity=partial` on a swapchain whose images cannot be copied:
    /// the check reads the backend's own rotation of offscreen images, which does not prove that
    /// a device keeps its images; noted once for each swapchain)
    /// and `RetentionUnavailable` (the retention check was asked for and its render pass could
    /// not be made, or the swapchain could not be made again for it, or `retain=look` was asked
    /// for beside a live `identity=partial` check: no check) and, on a device
    /// with present fences, `PresentFencesEmpty` (a present went without a fence, so its
    /// swapchain is replaced on the device wait; or the pool of fences could not be made at
    /// all), `RetiredSwapchainLeak` (a replaced swapchain was leaked because a fence of its
    /// presents did not signal in time) and `AcquiredImageReleaseFailed` (the semaphore of a
    /// frame whose submit failed could not be consumed, its image could not be put back, or
    /// there was no swapchain to put it back to). With partial redraw on, also
    /// `PartialRedrawUnavailable` (its render pass could not be made: every frame is drawn in
    /// full) and `DamageHistoryShort` (a swapchain of more images than the damage history reaches
    /// back: every frame on it is drawn in full; noted once for each swapchain).
    pub fn take_warnings(&mut self) -> Vec<Warning> {
        self.warnings.take()
    }

    /// Every warning count not yet reported, due or not; for when the backend is about to
    /// be dropped.
    pub fn flush_warnings(&mut self) -> Vec<Warning> {
        self.warnings.flush()
    }

    /// The scene drawn before the last one, emptied but with its memory, once the backend no
    /// longer needs it; giving it back to the thread that builds scenes spares both threads
    /// the allocations.
    pub fn take_spare_scene(&mut self) -> Option<Scene> {
        self.kept.spare.take()
    }

    fn warn(&mut self, kind: &'static str) {
        self.warnings.note(kind);
    }

    /// Replaces the swapchain for the current surface size; `None` while the
    /// surface has no area. The caller tells `self.flow` (see [`FrameLoop::replaced`]).
    fn recreate_swapchain(&mut self) -> Result<(), RenderError> {
        // SAFETY: the wait for idle finishes every submission, so no batch that refers to the
        // old swapchain's semaphores, framebuffers or images is still running when they are
        // destroyed, and no submission reads a frame's staging bytes when they are wiped; a
        // failed wait returns before either. With present fences the old swapchain is destroyed
        // only after the fences of its own presents signalled (`PresentFences::retire`, which
        // `retire_swapchain` calls), and an image acquired by a frame whose submit failed was
        // put back by `FrameOps::abandon` when every step of `release_unpresented` succeeded.
        // Where a present passed no fence (present fences off, or `PresentFencesEmpty`), or a
        // step of that release failed (`AcquiredImageReleaseFailed` counted), destroying the old
        // swapchain assumes the presentation engine holds none of its semaphores or images after
        // the wait, which the specification does not settle (`Swapchain::destroy`).
        unsafe {
            // The device is idle (a resize, a surface with no area, an outdated
            // swapchain), so the last uploads' glyph pixels are wiped from staging here
            // rather than at each slot's next frame.
            let device = &self.gpu.device;
            // SAFETY: the wait is `device_wait_idle`, which returns `Ok` only once no
            // submission reads any frame's staging buffer.
            wipe_all_once_idle(
                || device.device_wait_idle(),
                self.frames.iter_mut().map(|f| &mut f.staging),
            )
            .map_err(vk_err)?;
            let copies = self.swapchain_wants_transfer_src();
            #[cfg(all(test, target_os = "linux"))]
            let copies = copies || headless::copies_frames();
            let old = self.swapchain.take();
            let old_handle = old.as_ref().map_or(vk::SwapchainKHR::null(), |s| s.handle);
            let fresh = Swapchain::new(
                &self.gpu,
                self.format,
                self.pipelines.render_pass,
                self.size,
                old_handle,
                copies,
            );
            if let Some(old) = old {
                // SAFETY: the device is idle (the wait above) and every present of `old` went
                // through `take_present_fence` and `note_presented_fence` (`Draw::present`).
                self.retire_swapchain(old);
            }
            self.swapchain = fresh?;
        }
        self.glass.forget_backdrops();
        self.make_depth_targets();
        self.start_partial_history();
        self.arm_retention();
        // SAFETY: the wait for idle at the top of this function returned `Ok` and nothing was
        // submitted since, so no submission uses the old rotation images; `init` made the frames'
        // command buffers before the first swapchain.
        unsafe { self.remake_check_images() };
        if let Some(sc) = &self.swapchain
            && select::extent_mismatch((sc.extent.width, sc.extent.height), self.size)
        {
            self.warn(WARN_EXTENT_MISMATCH);
        }
        Ok(())
    }

    fn swapchain_extent(&self) -> Option<(u32, u32)> {
        self.swapchain
            .as_ref()
            .map(|sc| (sc.extent.width, sc.extent.height))
    }

    /// Makes the partial redraw state when `on` and the render pass that loads can be made;
    /// counts one `PartialRedrawUnavailable` warning when it cannot. The swapchain `init` made
    /// came before the state, so it gets its history here: a new swapchain does the same through
    /// [`Self::start_partial_history`].
    ///
    /// # Safety
    /// `init` has run (the device and the swapchain's format exist), and no command buffer
    /// recorded before this call is still being recorded.
    unsafe fn start_partial_redraw(&mut self, on: bool) {
        if !on {
            return;
        }
        // SAFETY: `init` made the device and the swapchain's format (caller).
        match unsafe { PartialRedraw::new(&self.gpu.device, self.format.format) } {
            Ok(partial) => {
                self.partial = Some(partial);
                self.start_partial_history();
            }
            Err(_) => self.warn(WARN_PARTIAL_UNAVAILABLE),
        }
    }

    /// A swapchain was made, or the surface has none: the tracker forgets its frames, the
    /// swapchain gets a history of unknown images (so every image's first frame is full damage),
    /// and a swapchain of more images than the history reaches back counts one
    /// `DamageHistoryShort` warning. Nothing with the path off.
    fn start_partial_history(&mut self) {
        let images = self
            .swapchain
            .as_ref()
            .map_or(0, |sc| sc.image_count() as usize);
        let Some(partial) = self.partial.as_mut() else {
            return;
        };
        let (history, short) = partial.new_swapchain(images);
        if let Some(sc) = self.swapchain.as_mut() {
            sc.history = history;
        }
        if short {
            self.warn(WARN_DAMAGE_HISTORY_SHORT);
        }
    }
}

impl Backend for VulkanBackend {
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        self.size = size;
        self.recreate_swapchain()?;
        self.flow.replaced();
        Ok(())
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        self.draw_wanting(frame, None)
    }

    fn draw_at(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        self.draw_wanting(frame, desired_present_ns)
    }

    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        // SAFETY: this backend's `PurgeOps::wait_idle` is `device_wait_idle`, which returns
        // `Ok` only once every submission has finished, so none reads the ring or staging; its
        // picture step's clear ends with another `device_wait_idle`, and an error from it skips
        // the wipe.
        unsafe { crate::purge::run_purge(self, purge) }
    }
}

impl VulkanBackend {
    /// [`Backend::draw_at`]: draws `frame`, whose present carries `desired_present_ns` when the
    /// device was made with the extension. The time goes to this frame's present only: a redraw
    /// or a purge's present has none.
    fn draw_wanting(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        let FramePacket {
            scene,
            uploads,
            clear,
        } = frame;
        // Keep uploads until they are recorded, so a skipped frame loses none
        // (steps before the last resize are dropped as they are superseded).
        self.queue_frame_uploads(uploads);
        let result = self.run(&scene, clear, desired_present_ns, |flow, ops| {
            flow.draw(ops)
        });
        self.kept.keep(scene, clear);
        // The check draws the kept scene, so it runs after the scene is kept.
        let result = self.run_retention_check(result);
        self.with_failed_pictures(result)
    }

    /// `result` with the picture slots marked failed since the last frame's statistics, on
    /// success. A frame that failed keeps them for the next one that succeeds: the host takes
    /// them only from a frame's statistics.
    fn with_failed_pictures(
        &mut self,
        result: Result<FrameStats, RenderError>,
    ) -> Result<FrameStats, RenderError> {
        result.map(|stats| FrameStats {
            failed_pictures: self.pictures.take_failed(),
            ..stats
        })
    }

    /// True when the last frame may not be on screen as drawn: it was skipped (its fence or
    /// image did not come in time), or it went to a swapchain that does not match the
    /// surface (the swapchain is marked for recreation, or it was created at another size
    /// than the one asked for). On rotation Android reports the new size a moment late, so
    /// the frame drawn right after a resize can be stretched by the compositor. An app that
    /// draws only on change sends no further frame, so the caller redraws with
    /// [`VulkanBackend::redraw`].
    pub fn stale(&self) -> bool {
        self.kept.last.is_some() && self.flow.stale(self.swapchain_extent(), self.size)
    }

    /// How many frames this backend has presented, draws and redraws alike: a skipped frame,
    /// a failed one and one whose present found the swapchain out of date do not count. Tells
    /// the host when a frame it handed over is on screen.
    pub fn presented_frames(&self) -> u64 {
        self.flow.presented()
    }

    /// Draws the last scene again, recreating the swapchain first when a recreate is pending
    /// or the surface's size now differs from it. Does nothing while the surface still has the
    /// swapchain's size, unless the last frame was skipped (see `FrameLoop::redraw`).
    pub fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        let result = self.run_on_last(|flow, ops| flow.redraw(ops));
        let result = self.run_retention_check(result);
        self.with_failed_pictures(result)
    }

    /// Runs `step` of the frame loop on the kept last scene (a redraw, or a purge's full
    /// draw), keeping the scene; nothing without one.
    fn run_on_last(
        &mut self,
        step: impl FnOnce(&mut FrameLoop, &mut Draw<'_>) -> Result<FrameStats, RenderError>,
    ) -> Result<FrameStats, RenderError> {
        let Some((scene, clear)) = self.kept.last.take() else {
            return Ok(FrameStats::default());
        };
        let result = self.run(&scene, clear, None, step);
        self.kept.last = Some((scene, clear));
        result
    }

    /// Runs `step` of the frame loop with this backend doing the Vulkan calls. A present of the
    /// step carries `desired_present_ns` when it has a value and the device allows it.
    fn run(
        &mut self,
        scene: &Scene,
        clear: Rgba,
        desired_present_ns: Option<u64>,
        step: impl FnOnce(&mut FrameLoop, &mut Draw<'_>) -> Result<FrameStats, RenderError>,
    ) -> Result<FrameStats, RenderError> {
        self.warnings.next_frame();
        // Moved out (no allocation) so the loop and the backend it drives are borrowed apart.
        let mut flow = std::mem::take(&mut self.flow);
        let result = step(
            &mut flow,
            &mut Draw {
                backend: self,
                scene,
                clear,
                desired_present_ns,
            },
        );
        self.flow = flow;
        result
    }
}

/// What the backend's drop does with its GPU objects, by how its idle wait ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Teardown {
    /// Wipe the mappings and destroy every object.
    Destroy,
    /// Touch nothing on the GPU side and forget the objects: their memory stays mapped and
    /// owned by the process, so no other process gets it, and it is not wiped.
    Leak,
}

/// [`Teardown::Destroy`] after an idle wait that returned `Ok` or `ERROR_DEVICE_LOST` (the
/// specification counts no resource of a lost device as in use); [`Teardown::Leak`] after any
/// other result (out of host or device memory, unknown), after which a submission may still
/// run.
fn teardown_after(wait: Result<(), vk::Result>) -> Teardown {
    match wait {
        Ok(()) | Err(vk::Result::ERROR_DEVICE_LOST) => Teardown::Destroy,
        Err(_) => Teardown::Leak,
    }
}

/// One step of the backend's drop that follows its waits and the atlas clear ([`drop_steps`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropStep {
    /// Wipe the instance ring and every staging buffer, which no submission reads.
    WipeRingAndStaging,
    /// Leak every object and keep the Vulkan loader loaded; the drop ends here.
    Leak,
    /// Destroy every object.
    DestroyAll,
}

/// The backend's side of its drop, called by [`drop_steps`] in order.
trait DropOps {
    /// Waits for every present fence: [`Teardown::Leak`] when one did not signal in time or a
    /// swapchain was leaked earlier ([`VulkanBackend::wait_present_fences`]).
    fn wait_for_present_fences(&mut self) -> Teardown;
    /// Clears both glyph atlases and every picture texture to zero on the GPU and waits for the
    /// device to go idle again (`clear_atlases_now`).
    ///
    /// # Safety
    /// The device is idle: no submission is pending.
    unsafe fn clear_atlases(&mut self) -> Result<(), vk::Result>;
}

/// The steps of the backend's drop, in order, after the calls it makes on the way. `idle` is how
/// its idle wait ended. After a failed wait that is not a lost device a submission may still run,
/// so nothing else is called: only the leak. Otherwise the present fences are waited for, and
/// after a wait that succeeded (not after a lost device, where nothing new is submitted) the
/// glyph atlases are cleared, a leak because of a present fence included: the device is idle,
/// and glyph pixels must not stay in memory the process keeps. The clear submits work and waits
/// for the device again, so its own result counts: when that wait fails other than by a lost
/// device, the clear may still use objects, and the drop leaks. A leak still wipes the ring and
/// staging, which the clear does not read.
///
/// # Safety
/// `idle` is what `vkDeviceWaitIdle` returned for the device that `ops` drives.
unsafe fn drop_steps(
    idle: Result<(), vk::Result>,
    ops: &mut impl DropOps,
) -> [Option<DropStep>; 2] {
    if teardown_after(idle) == Teardown::Leak {
        return [Some(DropStep::Leak), None];
    }
    let mut leak = ops.wait_for_present_fences() == Teardown::Leak;
    if idle.is_ok() {
        // SAFETY: the idle wait succeeded (this function's contract), so no submission is
        // pending.
        leak |= teardown_after(unsafe { ops.clear_atlases() }) == Teardown::Leak;
    }
    if leak {
        [Some(DropStep::WipeRingAndStaging), Some(DropStep::Leak)]
    } else {
        [Some(DropStep::DestroyAll), None]
    }
}

impl DropOps for VulkanBackend {
    fn wait_for_present_fences(&mut self) -> Teardown {
        self.wait_present_fences()
    }

    unsafe fn clear_atlases(&mut self) -> Result<(), vk::Result> {
        // SAFETY: the device is idle (this method's contract), which is `clear_atlases_now`'s
        // duty.
        unsafe { self.clear_atlases_now() }
    }
}

impl Drop for VulkanBackend {
    fn drop(&mut self) {
        // The scenes are CPU memory; wiped first, whatever the GPU does.
        self.kept.wipe_scenes(false);
        // SAFETY: the device is valid; it is destroyed only below, after this wait.
        let wait = unsafe { self.gpu.device.device_wait_idle() };
        // Every present fence is waited for before anything is destroyed: a fence that does not
        // signal, or a swapchain leaked earlier, leaks the device too.
        // SAFETY: `wait` is what this backend's device returned just above.
        let steps = unsafe { drop_steps(wait, self) };
        for step in steps.into_iter().flatten() {
            match step {
                DropStep::WipeRingAndStaging => {
                    // SAFETY: the idle wait above returned `Ok` or `ERROR_DEVICE_LOST`, so no
                    // submission reads the ring or a staging buffer, which is
                    // `wipe_mappings`' duty; what may still run is the drop's own clear, which
                    // reads neither, and the presentation engine, which may use the swapchain. The
                    // mappings stay mapped, wiped. Nothing is submitted here: a failed clear may
                    // still use its command buffer.
                    unsafe { self.wipe_mappings() };
                }
                DropStep::Leak => {
                    // The other fields destroy nothing when they drop: they hold handles and a
                    // mapping, which stay as they are. The loader stays loaded under them. After a
                    // failed clear the images keep what they held: freeing them could take memory
                    // from under the GPU.
                    self.gpu.keep_loader_loaded();
                    return;
                }
                DropStep::DestroyAll => {
                    // SAFETY: `drop_steps` returns this step only after an idle wait that
                    // returned `Ok` or `ERROR_DEVICE_LOST`, a wait for every present fence
                    // that did not leak, and, after a successful idle wait, an atlas clear
                    // whose own idle wait returned `Ok` or `ERROR_DEVICE_LOST`.
                    unsafe { self.destroy_objects() };
                }
            }
        }
    }
}

impl VulkanBackend {
    /// Destroys every GPU object and the device, wiping the mappings first.
    ///
    /// # Safety
    /// The device is idle: `device_wait_idle` returned `Ok` or `ERROR_DEVICE_LOST`, and so did
    /// the idle wait that ends the atlas clear when one ran. `wait_present_fences` returned
    /// `Destroy`.
    unsafe fn destroy_objects(&mut self) {
        // SAFETY: the objects are destroyed and the mappings wiped only after both idle waits
        // returned `Ok` or `ERROR_DEVICE_LOST`, for which the specification counts no resource
        // as in use (this function's contract). With present fences the
        // fences of every present were waited for (`wait_present_fences`), and an image acquired
        // by a frame whose submit failed had its semaphore consumed and was put back
        // (`FrameOps::abandon`) when every step of `release_unpresented` succeeded. Where a
        // present passed no fence (present fences off, or `PresentFencesEmpty`), or a step of
        // that release failed (`AcquiredImageReleaseFailed` counted), destroying the swapchain,
        // its `render_finished` semaphores and each frame's `image_available` semaphore assumes
        // the presentation engine holds none of them or of the swapchain's images after the
        // wait, which the specification does not settle.
        unsafe {
            self.destroy_present_fences();
            let d = &self.gpu.device;
            // Zeroed by the drop's clear, or never by a lost device; before the command pool, which
            // frees its command buffers.
            self.glass.destroy(d);
            for mut atlas in [self.atlas.take(), self.color_atlas.take()]
                .into_iter()
                .flatten()
            {
                atlas.destroy(d);
            }
            // After the drop's clear, or after a lost device without it (D-SEC-11).
            self.destroy_pictures();
            let d = &self.gpu.device;
            self.ring_buffer.destroy(d);
            for mut f in self.frames.drain(..).rev() {
                // Wipes the whole buffer, the last upload's bytes with it.
                f.staging.destroy(d);
                d.destroy_fence(f.in_flight, None);
                d.destroy_semaphore(f.image_available, None);
            }
            // The stranded lab goes here too: its image and objects were kept because a lab
            // submission might still run, and this drop's idle wait (which succeeded, or the
            // device is lost, or the drop would have left everything) ends that.
            for mut lab in [self.lab.take(), self.stranded_lab.take()]
                .into_iter()
                .flatten()
            {
                // SAFETY: the idle wait above succeeded or the device is lost, so no lab
                // submission is pending; the command pool is destroyed only below.
                lab.destroy(d, self.command_pool);
            }
            if let Some(mut retention) = self.retention.take() {
                // SAFETY: the idle wait above succeeded or the device is lost, so no frame that
                // holds a copy is pending: the look pass and a stranded copy buffer can go.
                retention.destroy(d);
            }
            if let Some(mut partial) = self.partial.take() {
                // SAFETY: the idle wait above succeeded or the device is lost, so no frame that
                // uses the pass that loads is pending; the tracker wipes its hashes as it drops.
                partial.destroy(d);
            }
            // Frees the command buffers too.
            d.destroy_command_pool(self.command_pool, None);
            if let Some(mut timer) = self.timing.take() {
                timer.destroy(d);
            }
            if let Some(mut occlusion) = self.occlusion.take() {
                // SAFETY: the idle wait above succeeded or the device is lost, so no frame that
                // uses the pool is pending.
                occlusion.destroy(d);
            }
            if let Some(mut sc) = self.swapchain.take() {
                sc.destroy(&self.gpu);
            }
            self.pipelines.destroy(d);
            self.gpu.destroy();
        }
    }
}

#[cfg(test)]
mod tests;
