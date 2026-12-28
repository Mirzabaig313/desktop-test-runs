//! The Vulkan 1.1 implementation of [`Backend`], with two frames in flight.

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
#[cfg(any(test, feature = "lab"))]
mod lab;
#[cfg(not(any(test, feature = "lab")))]
#[path = "no_lab.rs"]
mod lab;
#[cfg(not(any(test, feature = "lab")))]
mod no_partial;
mod occlusion;
mod partial;
mod pictures;
mod pipelines;
#[cfg(any(test, feature = "lab"))]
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

/// The `ash` whose types [`PlatformSurface`] uses. A host names this one instead of declaring its
/// own.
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
#[cfg(any(test, feature = "lab"))]
use self::lab::{KeptLines, Lab, Retention};
use self::occlusion::{OcclusionPlan, OcclusionQueries, WARN_OCCLUSION_UNAVAILABLE};
#[cfg(any(test, feature = "lab"))]
use self::partial::PartialRedraw;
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

/// The device could not make the position pipelines. The backend draws with the interpolated ones.
const WARN_POSITION_UNAVAILABLE: &str = "PositionPipelinesFailed";
/// The device could not make the clamped pipelines, or the position pipelines had failed. The
/// backend draws with the set it had.
const WARN_CLAMPED_UNAVAILABLE: &str = "ClampedPipelinesFailed";
/// The device could not make the flat pipeline, so the opaque path stays off.
const WARN_OPAQUE_UNAVAILABLE: &str = "OpaquePipelineFailed";
/// The device could not give its depth mode, so the opaque path keeps paint order with runs. Also
/// reported when the lab asked for depth on a device without it.
const WARN_DEPTH_UNAVAILABLE: &str = "DepthModeFailed";
/// A present went without a fence, because the pool was empty or could not be made. The swapchain
/// is then replaced after a device wait.
const WARN_PRESENT_FENCES_EMPTY: &str = "PresentFencesEmpty";
/// A replaced swapchain was leaked because the fence of a present did not signal within
/// [`WAIT_TIMEOUT_NS`]. The backend's drop then leaks the device too.
const WARN_RETIRED_SWAPCHAIN_LEAK: &str = "RetiredSwapchainLeak";
/// The image or the semaphore of a frame whose submit failed could not be released. The host has to
/// drop the backend.
const WARN_IMAGE_RELEASE_FAILED: &str = "AcquiredImageReleaseFailed";
/// The limit of the fence wait and of the image acquire. It keeps the render thread's `stop()`,
/// which Android's UI thread calls in `surfaceDestroyed`, below the ANR limit.
///
/// A hung GPU can still block longer: some Android 11 drivers ignore the acquire timeout, and
/// `vkDeviceWaitIdle` has none.
pub const WAIT_TIMEOUT_NS: u64 = 1_000_000_000;

pub(crate) fn vk_err(r: vk::Result) -> RenderError {
    match r {
        vk::Result::ERROR_SURFACE_LOST_KHR => RenderError::SurfaceLost,
        vk::Result::ERROR_OUT_OF_DATE_KHR => RenderError::OutOfDate,
        r => RenderError::Device(r.as_raw()),
    }
}

/// Resets `cmd` and begins it for a single submission.
///
/// # Safety
/// `cmd` is not pending, and its pool has `RESET_COMMAND_BUFFER`.
unsafe fn restart_commands(d: &ash::Device, cmd: vk::CommandBuffer) -> Result<(), vk::Result> {
    let begin =
        vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
    // SAFETY: this function's contract.
    unsafe {
        d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())?;
        d.begin_command_buffer(cmd, &begin)
    }
}

struct Frame {
    cmd: vk::CommandBuffer,
    image_available: vk::Semaphore,
    in_flight: vk::Fence,
    staging: Staging<HostBuffer>,
}

/// The Vulkan [`Backend`]: draws scenes into a platform's window. It is `Send`, so it can move to
/// the render thread.
///
/// Dropping it waits until the GPU is idle, and for each present fence up to [`WAIT_TIMEOUT_NS`].
/// When the GPU or the presentation engine may still use an object after that, the drop leaks the
/// GPU objects. The leaked swapchain stays attached to the window, so a new backend on the same
/// window may fail with `ERROR_NATIVE_WINDOW_IN_USE_KHR`.
pub struct VulkanBackend {
    gpu: Gpu,
    format: vk::SurfaceFormatKHR,
    pipelines: Pipelines,
    /// The pipelines of the kinds that have variants.
    pipeline_set: PipelineSet,
    swapchain: Option<Swapchain>,
    /// `None` when the device has no present fences or the pool could not be made.
    present_fences: Option<PresentFences<Swapchain>>,
    command_pool: vk::CommandPool,
    frames: Vec<Frame>,
    ring_buffer: HostBuffer,
    ring: Ring,
    atlas: Option<AtlasTexture>,
    /// `None` until the first upload.
    color_atlas: Option<AtlasTexture>,
    pictures: PictureSlots<SlotTexture>,
    flow: FrameLoop,
    size: Size,
    kept: Kept,
    /// Reused by every frame.
    batches: Vec<Batch>,
    /// The route of each line of the current frame. Reused by every frame.
    line_routes: LineRoutes,
    warnings: WarningLog,
    /// `None` unless the GPU time is measured.
    timing: Option<GpuTimer>,
    /// `None` unless the frame report is on and the device draws with depth.
    occlusion: Option<OcclusionQueries>,
    report_on: bool,
    /// CPU time to record and submit the last frame.
    last_render_ns: u64,
    /// `None` unless the config asked for replay or a readback check.
    #[cfg(any(test, feature = "lab"))]
    lab: Option<Lab>,
    /// A lab whose frame failed while the GPU may still use its objects. The drop destroys it after
    /// its idle wait.
    #[cfg(any(test, feature = "lab"))]
    stranded_lab: Option<Lab>,
    /// The lines an ended lab had not yet handed out.
    #[cfg(any(test, feature = "lab"))]
    kept_lines: KeptLines,
    /// `None` unless the config asked for the retention check.
    #[cfg(any(test, feature = "lab"))]
    retention: Option<Retention>,
    /// [`RendererConfig::with_glass_drawn_again`].
    #[cfg(any(test, feature = "lab"))]
    glass_again: bool,
    /// `None` unless the config asked for partial redraw and its render pass could be made.
    #[cfg(any(test, feature = "lab"))]
    partial: Option<PartialRedraw>,
    /// Whether the opaque path is on. The packer then writes paint-order numbers into the
    /// instances.
    sequence_numbers: bool,
    /// How the opaque path keeps paint order.
    depth_mode: DepthMode,
    /// How the current frame is packed. Set by `write_instances`.
    frame_layout: FrameLayout,
    /// The runs of the current frame, for a split one. Reused by every frame.
    runs: Vec<Run>,
    /// `IdentityUnavailable` is counted once for depth frames.
    #[cfg(any(test, feature = "lab"))]
    depth_skip_noted: bool,
    /// `ReplayUnavailable` is counted once for frames whose layout replay cannot draw.
    #[cfg(any(test, feature = "lab"))]
    replay_skip_noted: bool,
    present_times: present_time::PresentTimeState,
    /// [`PlatformSurface::region_origin`].
    #[cfg(any(test, feature = "lab"))]
    region_origin: RegionOrigin,
    glass: GlassPass,
    /// Copies each frame out of its image.
    #[cfg(all(test, target_os = "linux"))]
    capture: Option<headless::Capture>,
}

impl VulkanBackend {
    /// Creates the backend for the window of `surface`, at `size`.
    ///
    /// `config` chooses the renderer's stages, each described at
    /// [`RendererStage`](crate::renderer_config::RendererStage). A stage the device cannot do, or
    /// one that needs another stage that is off, is left out and counted as a warning
    /// ([`VulkanBackend::take_warnings`]). The backend starts without it.
    ///
    /// # Safety
    /// The window of `surface` outlives the returned backend.
    pub unsafe fn new(
        surface: &dyn PlatformSurface,
        size: Size,
        config: &RendererConfig,
    ) -> Result<Self, RenderError> {
        let create_surface = |entry: &ash::Entry, instance: &ash::Instance| {
            // SAFETY: `Gpu::new` made the instance from `entry` with every name of
            // `surface.instance_extensions()` enabled.
            unsafe { surface.create(entry, instance) }
        };
        // Asked before the device is made, since extensions and features are enabled only then.
        #[cfg(any(test, feature = "lab"))]
        let incremental_present = partial::incremental_present_choice(config);
        #[cfg(not(any(test, feature = "lab")))]
        let incremental_present = false;
        let report_on = config.wants_frame_report();
        let choices = BackendChoices::of(config);
        // SAFETY: `create` returns a surface of the instance it is given (contract of
        // `PlatformSurface`), and its window outlives the backend (caller).
        let gpu = unsafe {
            Gpu::new(
                surface.instance_extensions(),
                incremental_present,
                choices.present_timing,
                report_on,
                create_surface,
            )
        }?;
        // SAFETY: `gpu` was just made.
        let mut backend = unsafe {
            Self::from_gpu(
                gpu,
                size,
                (choices.measure_gpu_time, choices.picture_form),
                #[cfg(any(test, feature = "lab"))]
                surface.region_origin(),
            )
        }?;
        backend.report_on = choices.frame_report;
        // SAFETY: the device is valid.
        unsafe { backend.glass.start(&backend.gpu, &mut backend.warnings) };
        if choices.position_pipelines {
            // SAFETY: `from_gpu` ran `init`, and no command buffer is recording.
            if unsafe { backend.use_position_pipelines() }.is_err() {
                backend.warn(WARN_POSITION_UNAVAILABLE);
            }
        }
        // SAFETY: as above.
        unsafe { backend.start_clamped_clip(&choices) };
        // SAFETY: as above. Before the lab, whose partial check needs to know whether the stage is
        // on.
        unsafe { backend.start_partial(config) };
        // SAFETY: as above. After the clamped pipelines, which the path needs, and before the lab,
        // which has a depth pass only in depth mode.
        unsafe { backend.start_opaque_path(config) };
        // SAFETY: as above, and the depth mode is chosen.
        unsafe { backend.start_occlusion() };
        // SAFETY: as above, and partial redraw and the opaque path were started.
        unsafe { backend.start_lab(&choices) };
        Ok(backend)
    }

    /// # Safety
    /// `gpu` must be valid.
    unsafe fn from_gpu(
        gpu: Gpu,
        size: Size,
        (measure_gpu_time, picture_form): (bool, PictureForm),
        #[cfg(any(test, feature = "lab"))] region_origin: RegionOrigin,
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
            #[cfg(any(test, feature = "lab"))]
            lab: None,
            #[cfg(any(test, feature = "lab"))]
            stranded_lab: None,
            #[cfg(any(test, feature = "lab"))]
            kept_lines: KeptLines::default(),
            #[cfg(any(test, feature = "lab"))]
            retention: None,
            #[cfg(any(test, feature = "lab"))]
            glass_again: false,
            #[cfg(any(test, feature = "lab"))]
            partial: None,
            sequence_numbers: false,
            depth_mode: DepthMode::Runs,
            frame_layout: FrameLayout::Plain,
            runs: Vec::new(),
            #[cfg(any(test, feature = "lab"))]
            depth_skip_noted: false,
            #[cfg(any(test, feature = "lab"))]
            replay_skip_noted: false,
            present_times: present_time::PresentTimeState::default(),
            #[cfg(any(test, feature = "lab"))]
            region_origin,
            glass: GlassPass::new(),
            #[cfg(all(test, target_os = "linux"))]
            capture: None,
        };
        // SAFETY: valid device. On an error `b` is dropped, which destroys what was made (null
        // handles are ignored).
        unsafe { b.init(clock) }?;
        Ok(b)
    }

    /// # Safety
    /// `self.gpu` is valid and nothing else was created. `clock` is `Some` only when the queue
    /// family has valid timestamp bits.
    unsafe fn init(&mut self, clock: Option<TimestampClock>) -> Result<(), RenderError> {
        // SAFETY: the device is valid and the create infos outlive each call.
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
                // Signalled, so the first wait on each frame returns at once.
                let fence = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
                f.in_flight = d.create_fence(&fence, None).map_err(vk_err)?;
            }
            self.ring_buffer =
                HostBuffer::new(&self.gpu, RING_BYTES, vk::BufferUsageFlags::VERTEX_BUFFER)?;
            if self.gpu.present_fences() {
                // SAFETY: the device is valid and has the extension (`Gpu::present_fences`).
                self.present_fences = retire::create_pool(d);
                if self.present_fences.is_none() {
                    // Not `self.warn`, which would borrow all of `self` while `d` is in use.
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

    /// Draws with the position pipelines from the next frame on. On an error the backend keeps the
    /// set it had.
    ///
    /// # Safety
    /// `init` has run, and no command buffer is recording.
    unsafe fn use_position_pipelines(&mut self) -> Result<(), RenderError> {
        // SAFETY: `init` made the pipelines on this device. The call only adds to them.
        unsafe { self.pipelines.create_position_set(&self.gpu.device) }?;
        self.choose_pipeline_set(PipelineSet::Position);
        Ok(())
    }

    /// Draws with `set` from the next frame on. Another set rounds coordinates differently, so
    /// partial redraw starts over with full damage.
    fn choose_pipeline_set(&mut self, set: PipelineSet) {
        self.pipeline_set = set;
        self.forget_partial();
    }

    /// Makes the clamped pipelines when the config or the readback check needs them, and draws with
    /// them when the config chose the stage. Counts a warning when the stage cannot be used.
    ///
    /// # Safety
    /// `init` has run, and no command buffer is recording.
    unsafe fn start_clamped_clip(&mut self, choices: &BackendChoices) {
        if choices.clamped_clip == ClampedClipChoice::WithoutPosition {
            self.warn(WARN_STAGE_NEEDS);
        }
        let plan = clamped_plan(
            choices.clamped_clip,
            choices.compares_clamp(),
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

    /// Makes the clamped set and draws with it when `draw` is set. On an error the backend keeps
    /// the set it had.
    ///
    /// # Safety
    /// As [`Self::use_position_pipelines`].
    unsafe fn make_clamped_pipelines(&mut self, draw: bool) -> Result<(), RenderError> {
        // SAFETY: `init` made the pipelines on this device. The call only adds to them.
        unsafe { self.pipelines.create_clamped_set(&self.gpu.device) }?;
        if draw {
            self.choose_pipeline_set(PipelineSet::Clamped);
        }
        Ok(())
    }

    /// Starts the opaque path when `config` chose it and the clamped set draws. Numbering, the flat
    /// pipeline and the depth mode are on together or not at all.
    ///
    /// # Safety
    /// As [`Self::use_position_pipelines`], and [`Self::start_clamped_clip`] has run.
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
        // `runs`, the only answer read here, does not depend on the depth mode.
        const DEPTH_MODE_NOT_CHOSEN: bool = false;
        if !opaque_make(started, DEPTH_MODE_NOT_CHOSEN).runs {
            return;
        }
        // SAFETY: `init` made the pipelines on this device. The call only adds one.
        if unsafe { self.pipelines.create_opaque_runs(&self.gpu.device) }.is_err() {
            self.warn(WARN_OPAQUE_UNAVAILABLE);
            self.sequence_numbers = false;
        }
        // SAFETY: this function's contract.
        unsafe { self.start_depth_mode(choices::depth_request(config)) };
    }

    /// Chooses the depth mode and makes the depth pass, its pipelines and the depth images. When
    /// the device cannot, the mode stays runs and a warning is counted.
    ///
    /// # Safety
    /// As [`Self::use_position_pipelines`].
    unsafe fn start_depth_mode(&mut self, request: DepthRequest) {
        // Without the flat pipeline no depth group is made, so the probe is not needed.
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
        // SAFETY: `init` made the device.
        let mode = match unsafe { probe_depth_mode(&self.gpu, extent, request) } {
            Ok(mode) => mode,
            Err(_) => {
                self.warn(WARN_DEPTH_UNAVAILABLE);
                return;
            }
        };
        // The lab asked for depth on a device without it.
        if depth_ignored(request, mode) {
            self.warn(WARN_DEPTH_UNAVAILABLE);
        }
        let make = opaque_make(true, mode.is_depth());
        if !depth_groups_wanted(make, self.pipelines.has_opaque_runs()) {
            return;
        }
        // SAFETY: `init` made the pipelines on this device, in `self.format`. The call only adds to
        // them.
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

    /// Makes the occlusion query pool when the frame report is on and the device draws with depth.
    ///
    /// # Safety
    /// `init` and [`Self::start_opaque_path`] have run.
    unsafe fn start_occlusion(&mut self) {
        let precise = self.gpu.occlusion_precise;
        let Some(plan) = OcclusionPlan::for_device(self.report_on, self.uses_depth(), precise)
        else {
            return;
        };
        // SAFETY: the device is valid, and `plan` asks for precise queries only when the feature is
        // enabled.
        self.occlusion = unsafe { OcclusionQueries::new(&self.gpu.device, plan) };
        if self.occlusion.is_none() {
            self.warn(WARN_OCCLUSION_UNAVAILABLE);
        }
    }

    /// Makes the depth images of the current swapchain in depth mode, unless it has them. On an
    /// error the mode becomes runs and a warning is counted.
    fn make_depth_targets(&mut self) {
        let DepthMode::Depth { memory_type } = self.depth_mode else {
            return;
        };
        let Some(sc) = self.swapchain.as_mut() else {
            return;
        };
        // SAFETY: the mode is depth only after `create_depth_groups` made the pass on this device
        // for `self.format`, and `memory_type` is a lazily allocated type (`depth_mode`). No
        // command uses this swapchain's framebuffers, and the call only adds some.
        let made = unsafe { sc.add_depth(&self.gpu, self.pipelines.depth_pass(), memory_type) };
        if made.is_err() {
            self.depth_mode = DepthMode::Runs;
            self.warn(WARN_DEPTH_UNAVAILABLE);
        }
    }

    /// Whether the opaque path keeps paint order by depth. It needs a lazily allocated memory type
    /// and D16 as a depth attachment.
    pub fn uses_depth(&self) -> bool {
        self.depth_mode.is_depth() && self.pipelines.has_depth_groups()
    }

    /// Whether [`FrameReport::hidden_pixels`] is an exact count. That needs the frame report and
    /// the device feature `occlusionQueryPrecise`. Without it the query only tells zero from
    /// non-zero.
    pub fn occlusion_precise(&self) -> bool {
        self.gpu.occlusion_precise
    }

    /// The Vulkan version in use as `(major, minor)`: the newest that the device and this backend
    /// support, at least 1.1.
    pub fn vulkan_version(&self) -> (u32, u32) {
        let v = self.gpu.api_version;
        (vk::api_version_major(v), vk::api_version_minor(v))
    }

    /// Whether the device draws in software (Mesa's lavapipe). The backend takes such a device only
    /// when no other can present to the surface.
    pub fn is_cpu_device(&self) -> bool {
        self.gpu.is_cpu
    }

    /// The GPU's name as the driver reports it, made safe for a `key=value` log line: printable
    /// ASCII without spaces or `=`, at most 64 bytes.
    pub fn device_name(&self) -> &str {
        self.gpu.device_name.as_str()
    }

    /// The driver's version (`VkPhysicalDeviceProperties::driverVersion`). Each vendor encodes it
    /// differently.
    pub fn driver_version(&self) -> u32 {
        self.gpu.driver_version
    }

    /// The GPU time of the last frame that was read, in nanoseconds: usually the frame two draws
    /// before the latest. `None` before the first result, or when the backend does not measure or
    /// the device cannot.
    ///
    /// The span runs from the start of the frame's command buffer to the end of its render pass. It
    /// can include the wait for the swapchain image. Uploads count, except in a frame that draws a
    /// glass backdrop, which uploads in an earlier command buffer.
    pub fn last_gpu_ns(&self) -> Option<u64> {
        self.timing.as_ref().and_then(GpuTimer::last_ns)
    }

    /// The backend's part of a [`FrameReport`], or `None` when the config did not ask for the
    /// report.
    ///
    /// The numbers are the latest of each kind and not all of one frame: `render_ns` is the last
    /// submitted frame's, `gpu_ns` is [`VulkanBackend::last_gpu_ns`], and `cost` is that of the
    /// last scene handed over, even when its frame was skipped. `hidden_pixels` is sampled once a
    /// second. `ui_ns` is 0: the host sets it. Pricing the scene takes time linear in its
    /// instances.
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
            #[cfg(any(test, feature = "lab"))]
            replay_median_ns: self.replay_median_ns(),
            #[cfg(any(test, feature = "lab"))]
            damage_pixels: partial::damage_pixels_of(self.partial.as_ref()),
            hidden_pixels: self.hidden_pixels(),
            ..report
        })
    }

    /// `None` also after a swapchain lost its depth images, since runs mode has no pass B.
    fn hidden_pixels(&self) -> Option<u64> {
        let occlusion = self.occlusion.as_ref().filter(|_| self.uses_depth())?;
        occlusion.last_hidden()
    }

    /// How the report prices `kept`.
    fn cost_routing(&self, kept: Option<&Scene>) -> ClipRouting {
        // Keeps the ring unread when it is not needed.
        let clamped = self.report_on && self.pipeline_set == PipelineSet::Clamped;
        let kept_lines = kept
            .filter(|_| clamped)
            .map(|scene| kept_line_count(&self.ring, scene));
        report_routing(self.pipeline_set, kept_lines)
    }

    /// The line of replay mode that is due, for the caller to log: `replay passes=<R> frames=20
    /// median_ns=<n> p10_ns=<n> p90_ns=<n> surface_px=<n>`, every 20 frames. With
    /// [`RendererConfig::with_glass_drawn_again`] it ends in ` glass_median_ns=<n> glass_p10_ns=<n>
    /// glass_p90_ns=<n>`, with `--` when a frame gave no time.
    #[cfg(any(test, feature = "lab"))]
    pub fn take_replay_line(&mut self) -> Option<String> {
        self.kept_lines.take_replay_line(self.lab.as_mut())
    }

    /// The line of the readback check that is due, for the caller to log: `identity stage=<name>
    /// differing_pixels=<n> max_channel_delta=<d> pixels=<n> pass=<0|1>`.
    ///
    /// `identity=partial` gives `identity stage=partial differing=<n> pixels=<n> pass=<0|1>`, and
    /// `identity=opaque` adds `order=<depth|runs>` after the stage and may give two lines in one
    /// string. A result not yet taken is replaced by the next frame's, but a failing one is kept
    /// over a passing one.
    #[cfg(any(test, feature = "lab"))]
    pub fn take_identity_line(&mut self) -> Option<String> {
        self.kept_lines.take_identity_line(self.lab.as_mut())
    }

    /// The line of the retention check that is due, for the caller to log. There is one for each
    /// swapchain the check ran on.
    ///
    /// The byte check gives `retention images=<n> usage=<flags> kept=<0|1|unknown> differing=<n>`,
    /// where `usage` is the surface's `supportedUsageFlags`. The look check gives `retention look
    /// images=<n> usage=<flags> frames=<n>`, or `frames=unknown reason=<word>` when it did not
    /// finish.
    #[cfg(any(test, feature = "lab"))]
    pub fn take_retention_line(&mut self) -> Option<String> {
        self.retention.as_mut().and_then(Retention::take_line)
    }

    /// The non-fatal conditions to report since the last call, each with how often it happened. A
    /// kind is reported the first time it happens, then at most once every 600 frames.
    pub fn take_warnings(&mut self) -> Vec<Warning> {
        self.warnings.take()
    }

    /// Every warning not yet reported, due or not. For when the backend is about to be dropped.
    pub fn flush_warnings(&mut self) -> Vec<Warning> {
        self.warnings.flush()
    }

    /// The scene before the last one, emptied but with its memory, for the thread that builds
    /// scenes to reuse.
    pub fn take_spare_scene(&mut self) -> Option<Scene> {
        self.kept.spare.take()
    }

    fn warn(&mut self, kind: &'static str) {
        self.warnings.note(kind);
    }

    /// Replaces the swapchain for the current surface size. It becomes `None` while the surface has
    /// no area.
    fn recreate_swapchain(&mut self) -> Result<(), RenderError> {
        #[cfg(all(test, target_os = "linux"))]
        let _loader = headless::LoaderHold::take();
        // SAFETY: after the wait for idle no submission uses the old swapchain or reads a staging
        // buffer, and a failed wait returns before either is touched. The presentation engine is a
        // different matter: `Swapchain::destroy` has the condition and what is assumed when a
        // present had no fence.
        unsafe {
            // Wipes the glyph pixels of the last uploads now, not at each slot's next frame.
            let device = &self.gpu.device;
            // SAFETY: `device_wait_idle` returns `Ok` only once no submission reads a staging
            // buffer.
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
                // SAFETY: the device is idle, and every present of `old` went through
                // `take_present_fence` and `note_presented_fence`.
                self.retire_swapchain(old);
            }
            self.swapchain = fresh?;
        }
        self.glass.forget_backdrops();
        self.make_depth_targets();
        self.start_partial_history();
        self.arm_retention();
        // SAFETY: nothing was submitted since the wait for idle, and `init` made the frames'
        // command buffers.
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
        // SAFETY: `PurgeOps::wait_idle` is `device_wait_idle`, after which no submission reads the
        // ring or staging. The picture step ends with another one, and its error skips the wipe.
        unsafe { crate::purge::run_purge(self, purge) }
    }
}

impl VulkanBackend {
    /// [`Backend::draw_at`]. The wanted time applies to this frame's present only.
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
        // Kept until they are recorded, so a skipped frame loses none.
        self.queue_frame_uploads(uploads);
        let result = self.run(&scene, clear, desired_present_ns, |flow, ops| {
            flow.draw(ops)
        });
        self.kept.keep(scene, clear);
        // After the scene is kept, since the check draws the kept scene.
        let result = self.run_retention_check(result);
        self.with_failed_pictures(result)
    }

    /// Adds the picture slots that failed since the last frame's statistics. A failed frame leaves
    /// them for the next one that succeeds.
    fn with_failed_pictures(
        &mut self,
        result: Result<FrameStats, RenderError>,
    ) -> Result<FrameStats, RenderError> {
        result.map(|stats| FrameStats {
            failed_pictures: self.pictures.take_failed(),
            ..stats
        })
    }

    /// Whether the last frame may not be on screen as drawn: it was skipped, or its swapchain does
    /// not match the surface. On a rotation Android reports the new size late, so the compositor
    /// can stretch the frame drawn right after a resize. The host then calls
    /// [`VulkanBackend::redraw`].
    pub fn stale(&self) -> bool {
        self.kept.last.is_some() && self.flow.stale(self.swapchain_extent(), self.size)
    }

    /// How many frames were presented, redraws included. A skipped or failed frame does not count,
    /// nor one that found the swapchain out of date.
    pub fn presented_frames(&self) -> u64 {
        self.flow.presented()
    }

    /// Draws the last scene again when its frame was skipped or the surface's size changed. Does
    /// nothing otherwise.
    pub fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        let result = self.run_on_last(|flow, ops| flow.redraw(ops));
        let result = self.run_retention_check(result);
        self.with_failed_pictures(result)
    }

    /// Runs `step` on the last scene, or does nothing when there is none.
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

    /// Runs `step` of the frame loop with this backend making the Vulkan calls.
    fn run(
        &mut self,
        scene: &Scene,
        clear: Rgba,
        desired_present_ns: Option<u64>,
        step: impl FnOnce(&mut FrameLoop, &mut Draw<'_>) -> Result<FrameStats, RenderError>,
    ) -> Result<FrameStats, RenderError> {
        self.warnings.next_frame();
        // Moved out so that the loop and the backend can be borrowed separately.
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

/// What the drop does with the GPU objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Teardown {
    /// Wipe the mappings and destroy every object.
    Destroy,
    /// Forget the objects. The process keeps their memory, not wiped.
    Leak,
}

/// A lost device uses no resource any more, so only other errors leak: a submission may still run
/// after them.
fn teardown_after(wait: Result<(), vk::Result>) -> Teardown {
    match wait {
        Ok(()) | Err(vk::Result::ERROR_DEVICE_LOST) => Teardown::Destroy,
        Err(_) => Teardown::Leak,
    }
}

/// One step of the drop, after its waits and the atlas clear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropStep {
    /// No submission reads them.
    WipeRingAndStaging,
    /// Leak every object and keep the Vulkan loader loaded. The drop ends here.
    Leak,
    /// Destroy every object.
    DestroyAll,
}

/// What [`drop_steps`] calls.
trait DropOps {
    /// [`Teardown::Leak`] when a fence did not signal in time or a swapchain was leaked earlier.
    fn wait_for_present_fences(&mut self) -> Teardown;
    /// Clears the glyph atlases and the picture textures on the GPU and waits until the device is
    /// idle again.
    ///
    /// # Safety
    /// The device is idle.
    unsafe fn clear_atlases(&mut self) -> Result<(), vk::Result>;
}

/// The steps of the backend's drop, in order. `idle` is how its idle wait ended.
///
/// The atlases are cleared even when a present fence leaks the objects, so that no glyph stays in
/// memory the process keeps. The clear submits work, so its own wait can leak too. A leak still
/// wipes the ring and staging, which the clear does not read.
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
        // SAFETY: the idle wait succeeded.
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
        // SAFETY: this method's contract.
        unsafe { self.clear_atlases_now() }
    }
}

impl Drop for VulkanBackend {
    fn drop(&mut self) {
        // CPU memory, so it can be wiped whatever the GPU does.
        self.kept.wipe_scenes(false);
        // SAFETY: the device is valid.
        let wait = unsafe { self.gpu.device.device_wait_idle() };
        // SAFETY: `wait` is what this device returned just above.
        let steps = unsafe { drop_steps(wait, self) };
        for step in steps.into_iter().flatten() {
            match step {
                DropStep::WipeRingAndStaging => {
                    // SAFETY: the idle wait returned `Ok` or `ERROR_DEVICE_LOST`. What may still
                    // run is the drop's own clear or the presentation engine, and neither reads the
                    // ring or staging.
                    unsafe { self.wipe_mappings() };
                }
                DropStep::Leak => {
                    // The other fields only hold handles, so dropping them destroys nothing. The
                    // loader must stay under them.
                    self.gpu.keep_loader_loaded();
                    return;
                }
                DropStep::DestroyAll => {
                    // SAFETY: `drop_steps` returns this step only after every wait returned `Ok` or
                    // `ERROR_DEVICE_LOST`.
                    unsafe { self.destroy_objects() };
                }
            }
        }
    }
}

impl VulkanBackend {
    /// Wipes the mappings and destroys every GPU object and the device.
    ///
    /// # Safety
    /// The device is idle: `device_wait_idle` returned `Ok` or `ERROR_DEVICE_LOST`, also after the
    /// atlas clear when one ran. `wait_present_fences` returned `Destroy`.
    unsafe fn destroy_objects(&mut self) {
        // SAFETY: no submission uses an object (this function's contract). For what the
        // presentation engine may hold, see `Swapchain::destroy`. The same holds for each frame's
        // `image_available`.
        unsafe {
            self.destroy_present_fences();
            let d = &self.gpu.device;
            // Before the command pool, which frees its command buffers.
            self.glass.destroy(d);
            for mut atlas in [self.atlas.take(), self.color_atlas.take()]
                .into_iter()
                .flatten()
            {
                atlas.destroy(d);
            }
            self.destroy_pictures();
            let d = &self.gpu.device;
            self.ring_buffer.destroy(d);
            for mut f in self.frames.drain(..).rev() {
                f.staging.destroy(d);
                d.destroy_fence(f.in_flight, None);
                d.destroy_semaphore(f.image_available, None);
            }
            // SAFETY: no submission of the lab or of partial redraw is pending. The command pool,
            // which owns their buffers, is destroyed below.
            self.destroy_lab();
            self.destroy_partial();
            let d = &self.gpu.device;
            // Frees the command buffers too.
            d.destroy_command_pool(self.command_pool, None);
            if let Some(mut timer) = self.timing.take() {
                timer.destroy(d);
            }
            if let Some(mut occlusion) = self.occlusion.take() {
                // SAFETY: no frame that uses the pool is pending.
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
