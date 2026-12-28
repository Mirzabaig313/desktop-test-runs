//! The glass pass on Vulkan. It carries out the steps of the glass plan (`draw_plan/glass/mod.rs`):
//! each surface's backdrop is drawn on a page, shrunk into the target of its layer and blurred
//! (`passes.rs`). The main pass then draws the surface with a pipeline that reads the target.
//!
//! The steps go into a command buffer of their own, submitted before the frame's. The frame's
//! buffer waits for the swapchain image and this one does not, so the GPU can start it early, and
//! its time has no wait for the display in it.
//!
//! The images are kept from frame to frame (`targets.rs`, `kept.rs`). They hold drawn pixels, so
//! each is zeroed before its first read and again before its memory is freed. When a surface turns
//! to its fallback because it may stand over a secret, every image is let go.
//!
//! A device that lacks something the pass needs draws every surface as its fallback (`support.rs`),
//! and so does one that takes too much GPU time for it (`glass/session/mod.rs`).

#[cfg(all(test, target_os = "linux"))]
use std::time::Duration;
use std::time::Instant;

use ash::vk;

use super::device::Gpu;
use super::purge::submit_and_wait;
use super::timing::{GpuTimer, TimestampClock};
use super::{restart_commands, vk_err};
use crate::backend::RenderError;
use crate::damage::FrameFacts;
use crate::draw_plan::GlassForm;
use crate::draw_plan::glass::{BackdropKeys, GlassPlan, MarkedSurfaces, WARN_GLASS_PASS_FAILED};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::Size;
use crate::glass::GlassTime;
use crate::glass::session::GlassSession;
use crate::pack::Packed;
use crate::picture_plan::PictureStamps;
use crate::scene::Scene;
use crate::warnings::WarningLog;

#[cfg(all(test, target_os = "linux"))]
use crate::glass::session::ToldTimes;

mod image;
mod kept;
mod passes;
mod pipelines;
mod support;
mod targets;

use self::kept::Kept;
pub(super) use self::passes::BackdropSource;
use self::passes::RenderPasses;
use self::pipelines::GlassPipelines;
pub(super) use self::pipelines::MainPass;
use self::targets::Maker;

/// The first timestamp is written once the commands before it have finished. With `TOP_OF_PIPE` the
/// time could include the frame before, and count it against the pass's budget. The software device
/// of the tests shows no difference.
const SPAN_START: vk::PipelineStageFlags = vk::PipelineStageFlags::BOTTOM_OF_PIPE;

/// The device has no timestamps, or no query pool could be made.
const NO_GPU_TIME: RenderError = RenderError::Unsupported("glass GPU time");

/// What the main pass draws the surfaces of a layer with.
pub(super) struct SurfaceDraw {
    pub(super) pipeline: vk::Pipeline,
    pub(super) layout: vk::PipelineLayout,
    pub(super) set: vk::DescriptorSet,
    /// The size of the layer's target in texels, pushed in place of the atlas size.
    pub(super) size: Size,
}

/// What the first frame with glass makes. It lives as long as the backend.
struct Made {
    passes: RenderPasses,
    pipelines: GlassPipelines,
    /// One for each frame slot. The backend's command pool frees them.
    commands: [vk::CommandBuffer; FRAMES_IN_FLIGHT as usize],
    /// Without it nothing would tell that the pass is too much for the device.
    timer: GpuTimer,
}

/// The state of the glass pass and the plan of the current frame.
pub(super) struct GlassPass {
    /// Every surface is drawn as its fallback from now on.
    ended: bool,
    made: Option<Made>,
    plan: Option<Box<GlassPlan>>,
    keys: BackdropKeys,
    kept: Kept,
    /// The surfaces of the last frame. Those over a secret are marked.
    surfaces: MarkedSurfaces,
    /// Whether the current frame runs the pass.
    running: bool,
    /// Where the packer put the current frame's instances.
    packed: Option<Packed>,
    /// `None` once the glass has ended for the session.
    session: Option<GlassSession>,
    /// When the current frame began, and the last frame of each slot.
    began: Option<Instant>,
    drawn: [Option<Instant>; FRAMES_IN_FLIGHT as usize],
    last_gpu_ns: Option<u64>,
    /// How many images can still be made before one fails.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) images_left: std::cell::Cell<Option<u32>>,
    /// Replaces the measured times.
    #[cfg(all(test, target_os = "linux"))]
    told: Option<ToldTimes>,
    /// Makes a frame fail after the zeroing was recorded.
    #[cfg(all(test, target_os = "linux"))]
    fails_record: bool,
    /// Replaces the clock.
    #[cfg(all(test, target_os = "linux"))]
    now: Option<Instant>,
}

impl GlassPass {
    pub(super) fn new() -> GlassPass {
        GlassPass {
            ended: false,
            made: None,
            plan: None,
            keys: BackdropKeys::new(),
            kept: Kept::new(),
            surfaces: MarkedSurfaces::default(),
            running: false,
            packed: None,
            session: None,
            began: None,
            drawn: [None; FRAMES_IN_FLIGHT as usize],
            last_gpu_ns: None,
            #[cfg(all(test, target_os = "linux"))]
            images_left: std::cell::Cell::new(None),
            #[cfg(all(test, target_os = "linux"))]
            told: None,
            #[cfg(all(test, target_os = "linux"))]
            fails_record: false,
            #[cfg(all(test, target_os = "linux"))]
            now: None,
        }
    }

    /// Checks the device and the session's limits, which may turn the pass off.
    ///
    /// # Safety
    /// `gpu` is valid.
    pub(super) unsafe fn start(&mut self, gpu: &Gpu, warnings: &mut WarningLog) {
        // SAFETY: this function's contract.
        let support = unsafe { support::of(gpu) };
        self.limit(support.draws_glass(clock_of(gpu)), warnings);
    }

    /// `strong` is whether the device has what the pass needs.
    fn limit(&mut self, strong: bool, warnings: &mut WarningLog) {
        self.session = GlassSession::start(strong, warnings);
        if self.session.is_none() {
            self.end();
        }
    }

    /// Plans the glass of `scene` and makes what the frame lacks. `pictures` gives what the picture
    /// slots hold in this frame. With `solid` every surface is drawn as its fallback. End the frame
    /// with [`GlassPass::frame_drawn`] or [`GlassPass::frame_failed`].
    ///
    /// # Safety
    /// `gpu` is valid and made what `main` names and `pool`, which has `RESET_COMMAND_BUFFER`.
    pub(super) unsafe fn begin(
        &mut self,
        (gpu, pool, main): (&Gpu, vk::CommandPool, MainPass),
        (scene, facts, pictures): (&Scene, FrameFacts, impl FnOnce() -> PictureStamps),
        (now, solid): (Instant, bool),
        warnings: &mut WarningLog,
    ) {
        #[cfg(all(test, target_os = "linux"))]
        let now = self.now.unwrap_or(now);
        self.began = Some(now);
        if self.kept.retire_idle(now) || solid {
            // The keys do not learn of the atlas uploads of a frame of fallbacks.
            self.keys.clear();
        }
        self.packed = None;
        self.running = !self.ended && !solid && (self.plan.is_some() || !scene.glass.is_empty());
        if !self.running {
            return;
        }
        let plan = self.plan.get_or_insert_with(|| Box::new(GlassPlan::new()));
        let pictures = pictures();
        plan.make((scene, &pictures), facts, &mut self.keys);
        plan.note_warnings(warnings);
        let surfaces = MarkedSurfaces::of(scene, plan);
        if surfaces.turned_since(self.surfaces) {
            self.retire_all();
            // Plan again, since the keys are gone with the images.
            if let Some(plan) = self.plan.as_mut() {
                plan.make((scene, &pictures), facts, &mut self.keys);
            }
        }
        self.surfaces = surfaces;
        // SAFETY: this function's contract.
        if unsafe { self.prepare(gpu, pool, main, now) }.is_err() {
            warnings.note(WARN_GLASS_PASS_FAILED);
            self.end();
        }
    }

    /// Makes what the planned frame lacks. An image that is replaced is retired, also when this
    /// fails.
    ///
    /// # Safety
    /// As [`GlassPass::begin`].
    unsafe fn prepare(
        &mut self,
        gpu: &Gpu,
        pool: vk::CommandPool,
        main: MainPass,
        now: Instant,
    ) -> Result<(), RenderError> {
        let Some(plan) = self.plan.as_deref() else {
            return Ok(());
        };
        if !plan.layers().iter().any(|layer| layer.is_live()) {
            return Ok(());
        }
        let made = match self.made.take() {
            Some(made) => made,
            // SAFETY: this function's contract.
            None => unsafe { Made::new(gpu, pool, main) }?,
        };
        let made = self.made.insert(made);
        let maker = Maker {
            gpu,
            passes: &made.passes,
            pipelines: &made.pipelines,
            #[cfg(all(test, target_os = "linux"))]
            images_left: &self.images_left,
        };
        for (i, layer) in plan.layers().iter().enumerate() {
            if !layer.is_live() {
                continue;
            }
            let (need, light_blur) = (layer.target(), layer.has_light_blur());
            debug_assert!(
                !layer.reused()
                    || self.kept.targets[i]
                        .as_ref()
                        .is_some_and(|t| t.holds(need) && (!light_blur || t.has_light_blur())),
                "a kept key's target holds its layer, with the light blur it reads"
            );
            // SAFETY: this function's contract.
            unsafe { self.kept.prepare_layer(maker, i, (need, light_blur), now) }?;
        }
        // SAFETY: this function's contract.
        unsafe { self.kept.prepare_page(maker, plan.page_target(), now) }
    }

    /// Turns the pass off for the backend's life. The images are zeroed by the current frame or the
    /// next, and then freed.
    pub(super) fn end(&mut self) {
        self.ended = true;
        self.running = false;
        self.retire_all();
        self.plan = None;
    }

    /// Lets every image go, so the next frame draws every backdrop again.
    fn retire_all(&mut self) {
        self.keys.clear();
        self.kept.retire_all();
    }

    pub(super) fn form(&self) -> GlassForm<'_> {
        match &self.plan {
            Some(plan) if self.running => GlassForm::Pass(plan),
            _ => GlassForm::Fallback,
        }
    }

    pub(super) fn note_packed(&mut self, packed: Packed) {
        self.packed = Some(packed);
    }

    /// The command buffer to submit before that of slot `slot`'s frame. `None` when the frame draws
    /// no backdrop.
    pub(super) fn commands(&self, slot: usize) -> Option<vk::CommandBuffer> {
        let draws = self.running && self.plan.as_ref().is_some_and(|plan| plan.has_steps());
        self.made
            .as_ref()
            .filter(|_| draws)
            .map(|made| made.commands[slot])
    }

    /// Begins [`GlassPass::commands`]. [`GlassPass::record`] ends it.
    ///
    /// # Safety
    /// `d` is the pass's device, and slot `slot`'s fence was waited on.
    pub(super) unsafe fn begin_commands(
        &self,
        d: &ash::Device,
        slot: usize,
    ) -> Result<Option<vk::CommandBuffer>, RenderError> {
        let Some(cmd) = self.commands(slot) else {
            return Ok(None);
        };
        // SAFETY: the slot's last submission has finished (caller), and the pool allows the reset
        // of a single buffer.
        unsafe { restart_commands(d, cmd) }.map_err(vk_err)?;
        Ok(Some(cmd))
    }

    /// Records the frame's glass work: the zeroing of the images that are new or let go, then every
    /// backdrop and its blur. `cmd` is that of [`GlassPass::commands`], which this ends, or the
    /// frame's own when only images are zeroed.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, for a frame of slot `slot`, whose fence was waited
    /// on. The ring holds the instances where [`GlassPass::note_packed`] said, and every texture of
    /// `source` is in `SHADER_READ_ONLY_OPTIMAL` when `cmd` gets here.
    pub(super) unsafe fn record(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        cmd: vk::CommandBuffer,
        source: &BackdropSource<'_>,
    ) -> Result<(), RenderError> {
        let draws = self.commands(slot).is_some();
        let d = &gpu.device;
        let Some(made) = self.made.as_mut() else {
            return Ok(());
        };
        // SAFETY: this function's contract. The images were made on this device.
        unsafe { self.kept.record_zeroes(d, cmd, &made.passes, slot) };
        #[cfg(all(test, target_os = "linux"))]
        if self.fails_record {
            return Err(RenderError::Device(-1));
        }
        if !draws {
            return Ok(());
        }
        let (Some(plan), Some(page), Some(packed)) = (&self.plan, &self.kept.page, &self.packed)
        else {
            return Err(passes::BAD_STEP);
        };
        let inputs = passes::Inputs {
            plan,
            passes: &made.passes,
            pipelines: &made.pipelines,
            targets: &self.kept.targets,
            page,
            packed,
            source,
        };
        // SAFETY: this function's contract. Every image in use was zeroed or drawn, which leaves it
        // in the layout the passes expect. The timer's last result was read (`settle`), and its
        // queries are reset before they are written.
        unsafe {
            made.timer.start_span(d, cmd, slot, SPAN_START);
            passes::record(gpu, cmd, &inputs)?;
            made.timer.end_frame(d, cmd, slot);
            d.end_command_buffer(cmd).map_err(vk_err)
        }
    }

    /// The frame of slot `slot` was submitted, with its glass work.
    pub(super) fn submitted(&mut self, slot: usize) {
        self.drawn[slot] = self.began;
        if self.commands(slot).is_some()
            && let Some(made) = self.made.as_mut()
        {
            made.timer.mark_submitted(slot);
        }
    }

    /// The keys hash every instance, but the backdrops lack those that were dropped from the ring.
    /// So a frame that dropped some leaves no key.
    pub(super) fn frame_drawn(&mut self) {
        self.keys.commit();
        if self.packed.is_some_and(|packed| packed.dropped) {
            self.keys.clear();
        }
    }

    /// The frame did not reach the screen, so what the targets hold is unknown.
    pub(super) fn frame_failed(&mut self) {
        self.keys.frame_failed();
    }

    /// Forgets what the targets hold but keeps the images. The next frame draws every backdrop
    /// again.
    pub(super) fn forget_backdrops(&mut self) {
        self.keys.clear();
    }

    /// Frees what the last frame of slot `slot` let go, and counts its GPU time against the budget,
    /// which may turn the pass off. Returns the time.
    ///
    /// # Safety
    /// `d` is the pass's device, and slot `slot`'s fence was waited on.
    pub(super) unsafe fn settle(
        &mut self,
        d: &ash::Device,
        slot: usize,
        warnings: &mut WarningLog,
    ) -> Option<u64> {
        // SAFETY: the slot's last submission has finished (caller).
        let time = unsafe {
            self.kept.settle(d, slot);
            self.read_time(d, slot)
        };
        self.note_time(time, warnings);
        time.map(|time| time.gpu_ns)
    }

    /// The time of slot `slot`'s last glass work, given once.
    ///
    /// # Safety
    /// As [`GlassPass::settle`].
    unsafe fn read_time(&mut self, d: &ash::Device, slot: usize) -> Option<GlassTime> {
        let timer = &mut self.made.as_mut()?.timer;
        // SAFETY: this function's contract. The timer belongs to this device.
        let gpu_ns = unsafe { timer.read(d, slot) }?;
        self.last_gpu_ns = Some(gpu_ns);
        #[cfg(all(test, target_os = "linux"))]
        if let Some(told) = &self.told {
            return Some(told.next());
        }
        let drawn = self.drawn[slot]?;
        Some(GlassTime { drawn, gpu_ns })
    }

    /// Called for every frame, since the backend of another window can end the session's glass.
    fn note_time(&mut self, time: Option<GlassTime>, warnings: &mut WarningLog) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.note_frame(time, warnings) {
            self.session = None;
            self.end();
        }
    }

    /// The GPU time in nanoseconds that [`GlassPass::settle`] read last.
    pub(super) fn last_gpu_ns(&self) -> Option<u64> {
        self.last_gpu_ns
    }

    /// What the main pass draws the surfaces of `layer` with. `pass_b` chooses between the depth
    /// pass and the colour-only pass.
    pub(super) fn surface_draw(&self, layer: usize, pass_b: bool) -> Option<SurfaceDraw> {
        let target = self.kept.targets.get(layer)?.as_ref()?;
        let pipelines = &self.made.as_ref()?.pipelines;
        Some(SurfaceDraw {
            pipeline: pipelines.surface(pass_b),
            layout: pipelines.surface_layout(),
            set: target.composite_set(),
            size: target.size(),
        })
    }

    /// The layout of the pipelines that draw the surfaces. `None` before the first frame with
    /// glass.
    pub(super) fn surface_layout(&self) -> Option<vk::PipelineLayout> {
        let made = self.made.as_ref()?;
        Some(made.pipelines.surface_layout())
    }

    /// Zeroes every image and frees it. After an error the images stay and the pass is off, since
    /// the device may still use them and `cmd`. Do not call this again before the device is idle.
    ///
    /// # Safety
    /// The device is idle, and the pool of `cmd` has `RESET_COMMAND_BUFFER`.
    pub(super) unsafe fn release_now(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
    ) -> Result<(), vk::Result> {
        self.keys.clear();
        let Some(made) = self.made.as_ref().filter(|_| self.kept.has_images()) else {
            return Ok(());
        };
        let (kept, passes, d) = (&self.kept, &made.passes, &gpu.device);
        // SAFETY: this function's contract. Nothing else uses the images.
        let zeroed =
            unsafe { submit_and_wait(gpu, cmd, |cmd| kept.record_release(d, cmd, passes)) };
        if zeroed.is_err() {
            self.ended = true;
            self.running = false;
            return zeroed;
        }
        #[cfg(all(test, target_os = "linux"))]
        super::headless::note_release(|| {
            let images = [self.kept.images(), self.kept.going()].concat();
            let read = |image: &image::GlassImage| {
                let of = (image.handle(), image.size(), image.plan().mips);
                // SAFETY: the device is idle, and `cmd` may be reset (caller).
                unsafe { super::headless::read_image(gpu, cmd, of) }
            };
            images.into_iter().map(read).collect()
        });
        // SAFETY: the device is idle again after the wait.
        unsafe { self.kept.destroy(d) };
        Ok(())
    }

    /// Destroys everything but the command buffers, which their pool frees.
    ///
    /// # Safety
    /// `d` is the pass's device, and it is idle or lost.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: this function's contract. The images go before the render passes, which their
        // framebuffers name.
        unsafe {
            self.kept.destroy(d);
            if let Some(mut made) = self.made.take() {
                made.pipelines.destroy(d);
                made.passes.destroy(d);
                #[cfg(all(test, target_os = "linux"))]
                super::headless::count_passes(-1);
                made.timer.destroy(d);
            }
        }
    }
}

/// `None` when the device has no timestamps.
fn clock_of(gpu: &Gpu) -> Option<TimestampClock> {
    TimestampClock::for_device(true, gpu.timestamp_valid_bits, gpu.timestamp_period_ns)
}

impl Made {
    /// A timer that cannot be made is an error, since the pass would run without a budget.
    ///
    /// # Safety
    /// As [`GlassPass::begin`].
    unsafe fn new(gpu: &Gpu, pool: vk::CommandPool, main: MainPass) -> Result<Made, RenderError> {
        let d = &gpu.device;
        let allocate = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(FRAMES_IN_FLIGHT);
        // SAFETY: this function's contract. What was made is destroyed on an error, and nothing was
        // recorded with it. `clock_of` checks that the queue family has valid timestamp bits.
        unsafe {
            let commands = d.allocate_command_buffers(&allocate).map_err(vk_err)?;
            let commands = std::array::from_fn(|slot| commands[slot]);
            let clock = clock_of(gpu).ok_or(NO_GPU_TIME)?;
            let mut passes = RenderPasses::new(d)?;
            let mut pipelines =
                GlassPipelines::new(d, &passes, main).inspect_err(|_| passes.destroy(d))?;
            let timer = GpuTimer::new(d, clock);
            #[cfg(all(test, target_os = "linux"))]
            let timer = super::headless::made_timer(d, timer);
            let timer = timer.ok_or(NO_GPU_TIME);
            let timer = timer.inspect_err(|_| {
                pipelines.destroy(d);
                passes.destroy(d);
            })?;
            #[cfg(all(test, target_os = "linux"))]
            super::headless::count_passes(1);
            Ok(Made {
                passes,
                pipelines,
                commands,
                timer,
            })
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
impl GlassPass {
    /// Removes the session's limits.
    pub(super) fn set_unlimited(&mut self) {
        self.session = None;
    }

    /// Stops the clock, which then moves only with [`GlassPass::age`].
    pub(super) fn stop_clock(&mut self) {
        self.now = Some(Instant::now());
    }

    pub(super) fn age(&mut self, by: Duration) {
        self.now = self.now.map(|now| now + by);
    }

    pub(super) fn plan(&self) -> Option<&GlassPlan> {
        self.plan.as_deref()
    }

    fn kept(&self) -> &Kept {
        &self.kept
    }
}

#[cfg(test)]
mod tests;
