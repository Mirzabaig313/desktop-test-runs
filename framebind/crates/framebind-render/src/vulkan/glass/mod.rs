//! The glass pass on Vulkan. A frame with a surface the glass plan (`draw_plan/glass/mod.rs`) gives a
//! backdrop carries out the plan's steps before its main pass: what lies under each surface drawn again on a
//! page at the surface's own size, shrunk to half size into its layer's target, and the blur over it
//! (`passes.rs`). The main pass then draws each surface with the glass pipeline, which reads the target. A
//! layer whose backdrop is the last frame's has no step.
//!
//! **A command buffer of its own.** The steps are recorded into a buffer the frame submits before its own, in
//! one call, with the atlas uploads and the picture steps that the backdrops sample. The frame's own buffer waits for the
//! swapchain's image at the colour attachment stage; the glass, which writes other images, does not, so the
//! GPU can start it early, and its time (below) holds no wait for the display. A frame with no step records
//! and submits one buffer, as it always did.
//!
//! **The images** (`targets.rs`, `kept.rs`) are made for the first frame that fills them, one target for each
//! glass layer and one page for all, with a light blur only for a layer that reads one, and kept: a frame
//! after it makes none. They hold drawn pixels. Each is zeroed before anything reads it, so that no pass
//! can show what its memory held before, and zeroed again before its memory goes: when a larger one replaces
//! it, when no frame has used it for [`TARGET_IDLE`](crate::draw_plan::glass::TARGET_IDLE), at a purge, and
//! when the backend is dropped. It is freed only once every frame that read it has finished.
//!
//! **A surface that turns to its fallback** (over a secret, marked by the paint walk with
//! [`Glass::fallback_only`](crate::scene::Glass::fallback_only), or over a secret picture, found by the glass
//! plan) leaves nothing of what it showed: in the frame where one may have turned
//! (`draw_plan/glass/marked/mod.rs` compares the frames' surfaces), every image is let go and made
//! again for what is still glass.
//!
//! **Partial redraw.** The steps do not depend on what the frame redraws: a kept target always holds the
//! whole backdrop of its key, and a frame that changes nothing under a surface has no step. What the frame
//! redraws depends on them: its own damage grows by the pixels of each surface whose reach it meets
//! (`GlassPlan::grow_damage`), before any image's region is made from it.
//!
//! **What the device must have** is asked once, at the start (`support.rs`), and with it the session's limits
//! begin (`glass/session/mod.rs`): a device that lacks some of it draws every surface as its fallback, and so
//! does one whose steps pass their budget of GPU time for many frames in a row, both for the session and with
//! one warning. A device that fails to make a pipeline or an image does so for the backend's life
//! ([`WARN_GLASS_PASS_FAILED`]). The pipelines are made for the first frame with glass, on the
//! render thread: an app with none pays for neither them nor the plan's lists.
//!
//! **The time** of a frame's steps is read from two timestamps round them, and given once
//! ([`GlassPass::settle`]): the first is written when everything the GPU was given before has finished, so
//! it holds no earlier frame's work, and leaves out what little of a page the GPU drew beside that.

#[cfg(all(test, target_os = "linux"))]
use std::time::Duration;
use std::time::Instant;

use ash::vk;

use super::device::Gpu;
use super::purge::submit_and_wait;
use super::timing::{GpuTimer, TimestampClock};
use super::vk_err;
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

/// The first timestamp of a frame's steps is written once every command before them has gone through this
/// stage. With `TOP_OF_PIPE` it could be written while the GPU still draws the frame before, whose time would
/// then count against the pass's budget.
///
/// `the_glass_time_starts_after_the_frame_before` holds the constant alone, as no test sees the difference: the
/// software device runs one submission after another, so both stages give the same time. In its place stands the check on a phone, `glass_gpu_ns` in the `report` lines while a
/// list scrolls (the glass pass plan, "Only a phone can show", step 3): the main pass's time in it would show.
const SPAN_START: vk::PipelineStageFlags = vk::PipelineStageFlags::BOTTOM_OF_PIPE;

/// The device gives no GPU time, or no pool to write it to.
const NO_GPU_TIME: RenderError = RenderError::Unsupported("glass GPU time");

/// What the main pass draws one layer's surfaces with.
pub(super) struct SurfaceDraw {
    pub(super) pipeline: vk::Pipeline,
    pub(super) layout: vk::PipelineLayout,
    /// The layer's rungs and the sampler.
    pub(super) set: vk::DescriptorSet,
    /// The size of the layer's target in texels, which the pipeline takes in the atlas size's place.
    pub(super) size: Size,
}

/// What is made for the first frame with glass and lives as long as the backend.
struct Made {
    passes: RenderPasses,
    pipelines: GlassPipelines,
    /// One for each frame slot, from the backend's command pool, which frees them.
    commands: [vk::CommandBuffer; FRAMES_IN_FLIGHT as usize],
    /// The pass does not run without it: nothing would say that its work is too much for the device.
    timer: GpuTimer,
}

/// What the backend keeps for the glass pass, and the plan of the frame being recorded.
pub(super) struct GlassPass {
    /// Off for good: every surface is drawn as its fallback quad.
    ended: bool,
    made: Option<Made>,
    plan: Option<Box<GlassPlan>>,
    keys: BackdropKeys,
    kept: Kept,
    /// The last frame's glass surfaces, those over a secret apart.
    surfaces: MarkedSurfaces,
    /// The frame being recorded runs the pass.
    running: bool,
    /// Where the packer put the instances of the frame being recorded, until it is drawn.
    packed: Option<Packed>,
    /// The session's limits: `None` once they ended the glass.
    session: Option<GlassSession>,
    /// When the frame being recorded began, and the last frame of each slot.
    began: Option<Instant>,
    drawn: [Option<Instant>; FRAMES_IN_FLIGHT as usize],
    last_gpu_ns: Option<u64>,
    /// Tests: how many images may still be made before one fails as the device's would.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) images_left: std::cell::Cell<Option<u32>>,
    /// Tests: the times of the frames that drew a backdrop, in place of the device's and the clock's.
    #[cfg(all(test, target_os = "linux"))]
    told: Option<ToldTimes>,
    /// Tests: a frame's recording fails once it has the zeroing in it, so nothing of it is submitted.
    #[cfg(all(test, target_os = "linux"))]
    fails_record: bool,
    /// Tests: the time of the next frame, in place of the clock's.
    #[cfg(all(test, target_os = "linux"))]
    now: Option<Instant>,
}

impl GlassPass {
    /// A pass that has drawn nothing. It asks the device for nothing.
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

    /// Holds the pass to the session's limits: it is off from the start on a device that lacks what it needs
    /// and in a session whose glass has ended.
    ///
    /// # Safety
    /// `gpu` is valid.
    pub(super) unsafe fn start(&mut self, gpu: &Gpu, warnings: &mut WarningLog) {
        // SAFETY: the caller's duty.
        let support = unsafe { support::of(gpu) };
        self.limit(support.draws_glass(clock_of(gpu)), warnings);
    }

    /// [`GlassPass::start`] on a device that has what the pass needs, or not (`strong`).
    fn limit(&mut self, strong: bool, warnings: &mut WarningLog) {
        self.session = GlassSession::start(strong, warnings);
        if self.session.is_none() {
            self.end();
        }
    }

    /// Plans `scene`'s glass for a frame of `facts` drawn at `now`, whose picture slots hold what `pictures` says
    /// once its picture steps are recorded, notes the plan's warnings, and makes what
    /// the frame lacks: the pipelines, the target of each layer that is blurred, and the page. With `solid` (a
    /// lab check that draws the scene before the backdrops are) the frame draws every surface as its fallback.
    /// The frame then ends with [`GlassPass::frame_drawn`] or [`GlassPass::frame_failed`].
    ///
    /// # Safety
    /// `gpu` is valid and made what `main` names and `pool`, from which every buffer may be reset alone.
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
            // A frame of fallbacks tells the keys of no atlas upload.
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
            // The plan goes by the keys that went with the images.
            if let Some(plan) = self.plan.as_mut() {
                plan.make((scene, &pictures), facts, &mut self.keys);
            }
        }
        self.surfaces = surfaces;
        // SAFETY: the caller's duties.
        if unsafe { self.prepare(gpu, pool, main, now) }.is_err() {
            warnings.note(WARN_GLASS_PASS_FAILED);
            self.end();
        }
    }

    /// Makes what the planned frame lacks. An image it replaces is retired, on an error too.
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
            // SAFETY: the caller's duties.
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
            // SAFETY: the caller's duty.
            unsafe { self.kept.prepare_layer(maker, i, (need, light_blur), now) }?;
        }
        // SAFETY: the caller's duty.
        unsafe { self.kept.prepare_page(maker, plan.page_target(), now) }
    }

    /// The pass goes off for the backend's life: what it held is zeroed by the frame being recorded, or the
    /// next one, and let go, and every surface is drawn as its fallback from that frame on.
    pub(super) fn end(&mut self) {
        self.ended = true;
        self.running = false;
        self.retire_all();
        self.plan = None;
    }

    /// Lets every image go and forgets every backdrop: the next frame draws and blurs each again.
    fn retire_all(&mut self) {
        self.keys.clear();
        self.kept.retire_all();
    }

    /// How the frame's surfaces are drawn.
    pub(super) fn form(&self) -> GlassForm<'_> {
        match &self.plan {
            Some(plan) if self.running => GlassForm::Pass(plan),
            _ => GlassForm::Fallback,
        }
    }

    /// Where the packer put the frame's instances.
    pub(super) fn note_packed(&mut self, packed: Packed) {
        self.packed = Some(packed);
    }

    /// The command buffer of the frame of slot `slot` that is submitted before its own: `None` when the frame
    /// draws no backdrop.
    pub(super) fn commands(&self, slot: usize) -> Option<vk::CommandBuffer> {
        let draws = self.running && self.plan.as_ref().is_some_and(|plan| plan.has_steps());
        self.made
            .as_ref()
            .filter(|_| draws)
            .map(|made| made.commands[slot])
    }

    /// [`GlassPass::commands`], reset and begun. [`GlassPass::record`] ends it.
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
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the slot's last submission, which held the buffer, has finished (caller), and its pool
        // allows a reset of one buffer (`begin`).
        unsafe {
            d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty())
                .and_then(|()| d.begin_command_buffer(cmd, &begin))
                .map_err(vk_err)?;
        }
        Ok(Some(cmd))
    }

    /// Records the frame's glass work into `cmd`: the zeroing of the images that are new and of those it let
    /// go, then every backdrop and its blur, from `source`, between two timestamps. `cmd` is
    /// [`GlassPass::commands`]' when the frame draws a backdrop, which this ends, and the frame's own when it
    /// has images to zero alone.
    ///
    /// # Safety
    /// `cmd` is recording outside a render pass, for a frame of slot `slot`, whose fence was waited on. The
    /// ring holds the frame's instances where [`GlassPass::note_packed`] said, and each atlas and each picture
    /// slot's texture that `source` names is in `SHADER_READ_ONLY_OPTIMAL` when `cmd` gets here.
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
        // SAFETY: the caller's duties; every image is the pass's own, made on this device.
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
        // SAFETY: the caller's duties. Every image in use was zeroed, by this frame or an earlier one, or
        // drawn since, each of which leaves it in the layout the passes expect. The timer's queries are reset
        // in `cmd` before they are written, outside a render pass, and the slot's last ones were read
        // (`settle`). `cmd` is the pass's own buffer here, so it is ended here.
        unsafe {
            made.timer.start_span(d, cmd, slot, SPAN_START);
            passes::record(gpu, cmd, &inputs)?;
            made.timer.end_frame(d, cmd, slot);
            d.end_command_buffer(cmd).map_err(vk_err)
        }
    }

    /// The frame of slot `slot` was submitted, its glass work with it.
    pub(super) fn submitted(&mut self, slot: usize) {
        self.drawn[slot] = self.began;
        if self.commands(slot).is_some()
            && let Some(made) = self.made.as_mut()
        {
            made.timer.mark_submitted(slot);
        }
    }

    /// The frame was drawn: its keys hold. A frame that dropped instances keeps none, since the keys hash
    /// them all while the backdrops drew the ones the ring kept.
    pub(super) fn frame_drawn(&mut self) {
        self.keys.commit();
        if self.packed.is_some_and(|packed| packed.dropped) {
            self.keys.clear();
        }
    }

    /// The frame was planned and did not reach the screen: no target is known to hold its key's blur.
    pub(super) fn frame_failed(&mut self) {
        self.keys.frame_failed();
    }

    /// Forgets every backdrop's key, keeping the images: the next frame blurs each again.
    pub(super) fn forget_backdrops(&mut self) {
        self.keys.clear();
    }

    /// Frees what the last frame of slot `slot` let go, and counts the GPU time of its glass work against the
    /// budget. The time that passes it turns the pass off before the next frame is planned: that frame draws
    /// every surface as its fallback, and zeroes and lets go every image. Gives the time, for the lab.
    ///
    /// # Safety
    /// `d` is the pass's device, and slot `slot`'s fence was waited on.
    pub(super) unsafe fn settle(
        &mut self,
        d: &ash::Device,
        slot: usize,
        warnings: &mut WarningLog,
    ) -> Option<u64> {
        // SAFETY: the caller's duty: the slot's last submission has finished.
        let time = unsafe {
            self.kept.settle(d, slot);
            self.read_time(d, slot)
        };
        self.note_time(time, warnings);
        time.map(|time| time.gpu_ns)
    }

    /// The time of the glass work of slot `slot`'s last frame. Each is given once; `None` for a frame that
    /// drew no backdrop, and when the device gave none.
    ///
    /// # Safety
    /// As [`GlassPass::settle`].
    unsafe fn read_time(&mut self, d: &ash::Device, slot: usize) -> Option<GlassTime> {
        let timer = &mut self.made.as_mut()?.timer;
        // SAFETY: the caller's duties, and the timer is this device's.
        let gpu_ns = unsafe { timer.read(d, slot) }?;
        self.last_gpu_ns = Some(gpu_ns);
        #[cfg(all(test, target_os = "linux"))]
        if let Some(told) = &self.told {
            return Some(told.next());
        }
        let drawn = self.drawn[slot]?;
        Some(GlassTime { drawn, gpu_ns })
    }

    /// Counts one frame's time, or none, against the session's budget. Each frame asks, so the pass goes off
    /// too when another window's backend ended the session's glass.
    fn note_time(&mut self, time: Option<GlassTime>, warnings: &mut WarningLog) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !session.note_frame(time, warnings) {
            self.session = None;
            self.end();
        }
    }

    /// The last time [`GlassPass::settle`] read.
    pub(super) fn last_gpu_ns(&self) -> Option<u64> {
        self.last_gpu_ns
    }

    /// What the main pass draws layer `layer`'s surfaces with, in pass B or in the colour-only pass; `None`
    /// when the frame has no such layer.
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

    /// The layout of the pipelines that draw the surfaces, one for every layer; `None` before the first frame
    /// that draws glass.
    pub(super) fn surface_layout(&self) -> Option<vk::PipelineLayout> {
        let made = self.made.as_ref()?;
        Some(made.pipelines.surface_layout())
    }

    /// Zeroes every image on the GPU with `cmd`, waits for it, and frees them all. On an error they stay, since
    /// the device may still be busy with them, and the pass is off. The device may work on `cmd` then too, so
    /// this is not called again before another idle wait: after a purge that failed, the backend's drop waits
    /// and zeroes them once more; after its own clear failed it leaks them.
    ///
    /// # Safety
    /// The device is idle, and `cmd` is a buffer of a pool that allows its reset alone.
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
        // SAFETY: the caller's duties; what is recorded are render passes over images nothing else uses.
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
                // SAFETY: the device is idle, and `cmd` may be reset (this function's contract).
                unsafe { super::headless::read_image(gpu, cmd, of) }
            };
            images.into_iter().map(read).collect()
        });
        // SAFETY: the wait above returned `Ok`, so the device is idle again.
        unsafe { self.kept.destroy(d) };
        Ok(())
    }

    /// Destroys everything but the command buffers, which their pool frees.
    ///
    /// # Safety
    /// `d` is the pass's device, and it is idle or lost.
    pub(super) unsafe fn destroy(&mut self, d: &ash::Device) {
        // SAFETY: the caller's duty; the images go before the passes their framebuffers name.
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

/// The clock of `gpu`'s timestamps; `None` on a device that gives no GPU time.
fn clock_of(gpu: &Gpu) -> Option<TimestampClock> {
    TimestampClock::for_device(true, gpu.timestamp_valid_bits, gpu.timestamp_period_ns)
}

impl Made {
    /// Nothing is left behind on an error but the command buffers, which their pool frees. A timer that
    /// cannot be made is an error too: the pass would run with no budget.
    ///
    /// # Safety
    /// As [`GlassPass::begin`].
    unsafe fn new(gpu: &Gpu, pool: vk::CommandPool, main: MainPass) -> Result<Made, RenderError> {
        let d = &gpu.device;
        let allocate = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(FRAMES_IN_FLIGHT);
        // SAFETY (whole block): the caller's duties; on an error what was made is destroyed, and nothing was
        // recorded with it. The timer is made only for a queue family with valid timestamp bits.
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
    /// Takes the session's limits off.
    pub(super) fn set_unlimited(&mut self) {
        self.session = None;
    }

    /// Every frame from here on is drawn at one moment, which [`GlassPass::age`] alone moves.
    pub(super) fn stop_clock(&mut self) {
        self.now = Some(Instant::now());
    }

    /// Draws the frames from here on `by` later, so every image is that much older.
    pub(super) fn age(&mut self, by: Duration) {
        self.now = self.now.map(|now| now + by);
    }

    /// The plan of the last frame.
    pub(super) fn plan(&self) -> Option<&GlassPlan> {
        self.plan.as_deref()
    }

    fn kept(&self) -> &Kept {
        &self.kept
    }
}

#[cfg(test)]
mod tests;
