//! Hidden pixels on the device: one occlusion query around pass B of a depth frame.
//!
//! A depth frame of the opaque path draws pass A (every opaque interior, nearest first) and then
//! pass B (every other primitive, in paint order) in one render pass. The depth test rejects the
//! fragments of pass B that a later interior covers. One occlusion query, begun before pass B's
//! first draw and ended after its last, counts the samples that passed that test. The area pass B
//! rasterises (the cost model, [`pass_b_drawn_px`]) less that count is the area the test
//! rejected: [`FrameReport::hidden_pixels`](crate::report::FrameReport::hidden_pixels). Pricing
//! the area is one linear walk of the scene in runs order, with no pair search, once a sampling
//! interval.
//!
//! The pool exists only when the frame report is on and the device draws with depth
//! ([`OcclusionPlan::for_device`]); otherwise no command differs from a backend without
//! occlusion queries. A sample is taken once a second, on a depth frame of the app
//! ([`Sampler`], [`eligible_for_sample`]). The query is an explicit input of the production
//! frame's draw call; the lab's draws, which share the draw walk, pass none.
//!
//! Slot `fi`'s result is read when frame `fi` is recorded again, after that frame's fence wait,
//! with `get_query_pool_results` into one `u64` (`TYPE_64`, no `WAIT`), so it belongs to the
//! frame drawn two draws earlier. The read never waits: a result that is not ready, a slot that
//! was never submitted and a failed read all give no new number, and the last number stays while
//! it is young. A number is dropped once a sampling second passes with no depth frame of the
//! app, and once it is [`MAX_HIDDEN_AGE_NS`] old, so a number shown is that of a recent frame.
//! The query is reset by the frame's command buffer, outside the render pass, before the pass
//! begins.
//!
//! The query is `PRECISE` only when the device was made with `occlusionQueryPrecise`. Without
//! it the count is zero or non-zero, and [`hidden_pixels_of`] says what the report reads then.
//!
//! The decoding (the area, the count, the sampling, the slot state, where in a frame's steps the
//! query begins) is pure and tested; the Vulkan calls run only on a device.

use std::time::Instant;

use ash::vk;

use super::FRAMES_IN_FLIGHT;
use crate::draw_plan::{FrameLayout, PipelineRef, Step};
use crate::geometry::Size;
use crate::renderer_config::{RendererConfig, RendererStage, StageChoice};
use crate::scene::Scene;

/// Reported when the occlusion query pool could not be made: the backend draws without it and the
/// report's `hidden_pixels` stays `None`.
pub(super) const WARN_OCCLUSION_UNAVAILABLE: &str = "OcclusionPoolFailed";

/// Size of the occlusion query pool. A sampled frame takes the next query in turn, so a query is
/// reset again only after this many samples, and never while the frames in flight still hold an
/// unread one.
pub(super) const MAX_OCCLUSION_QUERIES: u32 = 4;

const _: () = assert!(
    MAX_OCCLUSION_QUERIES > FRAMES_IN_FLIGHT,
    "a query a frame in flight has not read must not be reset by the next sample"
);

/// Time between two samples: one depth frame a second is measured.
pub(super) const OCCLUSION_SAMPLE_INTERVAL_NS: i64 = 1_000_000_000;

/// How old a number may be, counted from the time of its sampled frame: two sampling intervals.
/// A result that stays unread would otherwise keep an old number for ever.
const MAX_HIDDEN_AGE_NS: i64 = 2_000_000_000;

const _: () = assert!(
    MAX_HIDDEN_AGE_NS >= 2 * OCCLUSION_SAMPLE_INTERVAL_NS,
    "a number must outlive the next sample and its read"
);

/// How exact the passed count is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Precision {
    /// `occlusionQueryPrecise` is enabled: the count is the number of samples that passed.
    Exact,
    /// It is not: the query tells zero from non-zero, and any non-zero value is not a count.
    ZeroOrNonZero,
}

/// What the occlusion queries are made with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OcclusionPlan {
    precise: bool,
}

impl OcclusionPlan {
    const fn exact() -> Self {
        Self { precise: true }
    }

    const fn zero_or_non_zero() -> Self {
        Self { precise: false }
    }

    /// The plan of a device, or `None` when no pool is wanted: the frame report is off, or the
    /// device draws without depth (no depth frame, so no pass B and no query). `precise_enabled`
    /// is whether the device was made with `occlusionQueryPrecise`.
    pub(super) fn for_device(report_on: bool, depth: bool, precise_enabled: bool) -> Option<Self> {
        (report_on && depth).then(|| {
            if precise_enabled {
                Self::exact()
            } else {
                Self::zero_or_non_zero()
            }
        })
    }

    /// The control flags of the query: `PRECISE` only when the feature was enabled, since a
    /// device that did not enable it must not be given the bit.
    pub(super) fn control_flags(self) -> vk::QueryControlFlags {
        if self.precise {
            vk::QueryControlFlags::PRECISE
        } else {
            vk::QueryControlFlags::empty()
        }
    }

    fn precision(self) -> Precision {
        if self.precise {
            Precision::Exact
        } else {
            Precision::ZeroOrNonZero
        }
    }
}

/// The pixels pass B drew and the depth test rejected: `drawn_px`, the area pass B rasterises,
/// less `passed`, the samples that passed.
///
/// `drawn_px` is a continuous area and `passed` counts rasterised samples, so the edges of each
/// primitive of pass B move the difference in either direction, by at most half a pixel for each
/// pixel of edge. The clamp at 0 (a count past the area gives 0, and so does an area that is not
/// a positive number) removes the negative errors and keeps the positive ones, so the result errs
/// upward.
///
/// With [`Precision::ZeroOrNonZero`] the count is not a count: the result is the whole drawn
/// area when no sample passed (pass B was hidden whole, which a boolean tells) and `None` when
/// one did, since no number is known then.
pub(super) fn hidden_pixels_of(drawn_px: f64, passed: u64, precision: Precision) -> Option<u64> {
    let drawn = if drawn_px.is_finite() && drawn_px > 0.0 {
        // Saturates for an area past `u64::MAX`, which no surface has.
        drawn_px.round() as u64
    } else {
        0
    };
    match precision {
        Precision::Exact => Some(drawn.saturating_sub(passed)),
        Precision::ZeroOrNonZero if passed == 0 => Some(drawn),
        Precision::ZeroOrNonZero => None,
    }
}

/// The area pass B rasterises for `scene` on `surface`: every class the shaders run on except the
/// interiors (`opaque_flat`, which pass A draws), priced before the depth test removes anything.
/// It is the model of [`Scene::cost_for`] with the opaque path on and its runs ordering, which
/// hides nothing and so needs none of the search for what later interiors cover.
///
/// It is an estimate: the model counts the continuous area of each primitive, and prices every
/// instance of the scene, so an instance the ring dropped or a glyph batch whose atlas is missing
/// is counted although it is not drawn.
pub(super) fn pass_b_drawn_px(scene: &Scene, surface: Size) -> f64 {
    let config = RendererConfig::new()
        .with_stage(RendererStage::PositionCoordinates, StageChoice::On)
        .with_stage(RendererStage::ClampedClip, StageChoice::On)
        .with_stage(RendererStage::OpaquePath, StageChoice::On)
        .with_lab_override(true)
        .with_depth(false);
    let cost = scene.cost_for(surface, &config);
    [
        cost.blended_plain,
        cost.rounded,
        cost.shadow,
        cost.glyph,
        cost.color_glyph,
        cost.line,
    ]
    .iter()
    .map(|class| class.area_px)
    .sum()
}

/// Whether a frame may be sampled: a depth frame of the app. A plain or runs frame has no pass B,
/// and the retention check's marker and held frames are not the app's.
pub(super) fn eligible_for_sample(layout: FrameLayout, app_frame: bool) -> bool {
    app_frame && layout == FrameLayout::Depth
}

/// When the next sample is taken: once a second, on an eligible frame. A frame that is not
/// eligible does not use up the second.
#[derive(Debug, Default)]
pub(super) struct Sampler {
    last_ns: Option<i64>,
}

impl Sampler {
    /// Whether the frame at `now_ns` is sampled; the first eligible frame is.
    pub(super) fn due(&mut self, now_ns: i64, eligible: bool) -> bool {
        let due = eligible && self.interval_over(now_ns);
        if due {
            self.last_ns = Some(now_ns);
        }
        due
    }

    /// Whether a sampling second has passed at `now_ns` since the last sample (or there was
    /// none): the next eligible frame is sampled.
    pub(super) fn interval_over(&self, now_ns: i64) -> bool {
        self.last_ns
            .is_none_or(|last| now_ns.saturating_sub(last) >= OCCLUSION_SAMPLE_INTERVAL_NS)
    }
}

/// One query of the pool, as the draw walk begins and ends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PassBQuery {
    pool: vk::QueryPool,
    index: u32,
    flags: vk::QueryControlFlags,
}

impl PassBQuery {
    /// Begins the query.
    ///
    /// # Safety
    /// `cmd` is recording inside a render pass, the query was reset earlier in `cmd`, outside any
    /// render pass, `device` is the pool's device, and the query is not active. `PRECISE` is in
    /// the flags only when the device enabled `occlusionQueryPrecise` (`OcclusionPlan`).
    pub(super) unsafe fn begin(self, device: &ash::Device, cmd: vk::CommandBuffer) {
        // SAFETY: `cmd_begin_query` needs a recording command buffer, a query that is reset and
        // not active, and the precise bit only on a device that enabled the feature. The caller
        // holds the first two: `OcclusionQueries::start_frame` records the reset of this query
        // in `cmd` before the render pass begins, and `PassBMarks` and `Closing` begin it once
        // for a frame. `flags` come from `OcclusionPlan::control_flags`, which sets `PRECISE`
        // only for a device made with the feature. `pool` is an occlusion pool of `device`
        // (`OcclusionQueries::new`) and `index` is below its size (`plan_frame`).
        unsafe { device.cmd_begin_query(cmd, self.pool, self.index, self.flags) };
    }

    /// Ends the query.
    ///
    /// # Safety
    /// `device` is the pool's device, and the query was begun in `cmd`, in the render pass `cmd`
    /// is still recording and the same subpass.
    unsafe fn end(self, device: &ash::Device, cmd: vk::CommandBuffer) {
        // SAFETY: `cmd_end_query` needs a query that is active in `cmd`, ended in the render
        // pass and subpass it began in. `Closing::record` is the only caller, and it ends only a
        // query this command buffer began: after `PassBMarks::before` gave the begin in the
        // frame's one render pass (`begin_frame_pass`), or after the `begin` of
        // `Closing::BeginAndEnd` right above it.
        unsafe { device.cmd_end_query(cmd, self.pool, self.index) };
    }
}

/// What is left to record for a frame's query after its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Closing<Q> {
    /// The frame has no query.
    Nothing,
    /// The query was begun before pass B's first draw: end it.
    End(Q),
    /// No step started pass B, so the query was not begun: begin and end it with nothing between,
    /// so its result is 0 and the query is not left unavailable.
    BeginAndEnd(Q),
}

impl Closing<PassBQuery> {
    /// Records what is left.
    ///
    /// # Safety
    /// `cmd` is recording inside the render pass, after the frame's last draw, and the query (when
    /// there is one) was reset earlier in `cmd`, outside any render pass, and begun only if
    /// `self` is [`Closing::End`]. `device` is the pool's device.
    pub(super) unsafe fn record(self, device: &ash::Device, cmd: vk::CommandBuffer) {
        // SAFETY: the duties of `begin` and `end` are this function's contract: a query that is
        // not begun is begun here, and one that was begun is ended once.
        unsafe {
            match self {
                Closing::Nothing => {}
                Closing::End(query) => query.end(device, cmd),
                Closing::BeginAndEnd(query) => {
                    query.begin(device, cmd);
                    query.end(device, cmd);
                }
            }
        }
    }
}

/// Where in a frame's steps a query begins and ends: before the first bind of a pipeline that is
/// not the flat opaque one (pass A's), and after the last step. Without a query it records nothing.
#[derive(Debug)]
pub(super) struct PassBMarks<Q> {
    query: Option<Q>,
    begun: bool,
}

impl<Q: Copy> PassBMarks<Q> {
    pub(super) fn new(query: Option<Q>) -> Self {
        Self {
            query,
            begun: false,
        }
    }

    /// The query to begin before `step`: the first step that binds a pass B pipeline. In a depth
    /// frame pass A binds the flat pipeline once and draws, and every other bind is pass B's.
    pub(super) fn before(&mut self, step: &Step) -> Option<Q> {
        let query = self.query?;
        if self.begun || !starts_pass_b(step) {
            return None;
        }
        self.begun = true;
        Some(query)
    }

    /// What to record after the last step.
    pub(super) fn finish(self) -> Closing<Q> {
        match (self.query, self.begun) {
            (None, _) => Closing::Nothing,
            (Some(query), true) => Closing::End(query),
            (Some(query), false) => Closing::BeginAndEnd(query),
        }
    }
}

/// Whether `step` binds a pipeline of pass B.
fn starts_pass_b(step: &Step) -> bool {
    matches!(
        step,
        Step::Bind { pipeline, .. } if !matches!(pipeline, PipelineRef::Opaque(_))
    )
}

/// The query planned for the frame being recorded and the area pass B draws, kept until the
/// frame's result is read.
#[derive(Clone, Copy, Debug)]
struct Planned {
    index: u32,
    drawn_px: f64,
    /// The time the frame was planned at.
    at_ns: i64,
}

/// A number read from a sampled frame, with that frame's time.
#[derive(Clone, Copy, Debug)]
struct Sampled {
    pixels: u64,
    at_ns: i64,
}

/// The occlusion query pool and what is known of each slot's query.
pub(super) struct OcclusionQueries {
    pool: vk::QueryPool,
    plan: OcclusionPlan,
    epoch: Instant,
    sampler: Sampler,
    /// The query the next sample takes.
    next: u32,
    /// The query of the frame being recorded, planned by [`OcclusionQueries::plan_frame`].
    current: Option<Planned>,
    /// Per frame slot: the query a submission reset and wrote, until it is read.
    pending: [Option<Planned>; FRAMES_IN_FLIGHT as usize],
    /// The last number read, until it is dropped as old ([`OcclusionQueries::drop_old_number`]).
    last_hidden: Option<Sampled>,
}

impl OcclusionQueries {
    fn with_pool(pool: vk::QueryPool, plan: OcclusionPlan) -> Self {
        Self {
            pool,
            plan,
            epoch: Instant::now(),
            sampler: Sampler::default(),
            next: 0,
            current: None,
            pending: [None; FRAMES_IN_FLIGHT as usize],
            last_hidden: None,
        }
    }

    /// The queries over the result of making the pool. `None` when the pool could not be made:
    /// hidden pixels are an aid, and the backend draws without them.
    fn from_pool(pool: Result<vk::QueryPool, vk::Result>, plan: OcclusionPlan) -> Option<Self> {
        pool.ok().map(|pool| Self::with_pool(pool, plan))
    }

    /// Creates the pool; `None` when the device could not make it.
    ///
    /// # Safety
    /// `device` is valid, and was made with `occlusionQueryPrecise` when `plan` is precise.
    pub(super) unsafe fn new(device: &ash::Device, plan: OcclusionPlan) -> Option<Self> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::OCCLUSION)
            .query_count(MAX_OCCLUSION_QUERIES);
        // SAFETY: `device` is valid (caller) and `info` outlives the call; an occlusion pool
        // needs no pipeline statistics flags, and the feature only matters when a query is begun
        // with the precise bit, which `OcclusionPlan::control_flags` allows only when enabled.
        let pool = unsafe { device.create_query_pool(&info, None) };
        Self::from_pool(pool, plan)
    }

    /// The hidden pixels of the last sampled frame whose result was read; `None` before the
    /// first, once a sampling second passed with no depth frame of the app, when the last sample
    /// had no number (an imprecise query that counted something) and once the number is
    /// [`MAX_HIDDEN_AGE_NS`] old.
    pub(super) fn last_hidden(&self) -> Option<u64> {
        self.last_hidden.map(|sampled| sampled.pixels)
    }

    fn now_ns(&self) -> i64 {
        i64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(i64::MAX)
    }

    /// Plans the frame about to be recorded at `now_ns`: its query when a sample is due and the
    /// frame is `eligible`, with `drawn_px` priced for it (called only then, so no frame that is
    /// not sampled walks its scene); `None` for every other frame. Replaces the earlier plan, and
    /// drops a number that is no longer current ([`OcclusionQueries::drop_old_number`]).
    pub(super) fn plan_frame(
        &mut self,
        now_ns: i64,
        eligible: bool,
        drawn_px: impl FnOnce() -> f64,
    ) -> Option<PassBQuery> {
        self.current = None;
        self.drop_old_number(now_ns, eligible);
        if !self.sampler.due(now_ns, eligible) {
            return None;
        }
        let index = self.next;
        self.next = (index + 1) % MAX_OCCLUSION_QUERIES;
        self.current = Some(Planned {
            index,
            drawn_px: drawn_px(),
            at_ns: now_ns,
        });
        Some(self.query(index))
    }

    /// Drops the number when it is not that of a recent depth frame: a sampling second is over
    /// and this frame is not a depth frame of the app to sample (the frames since then were runs
    /// or unsplit frames, or none was a depth frame), or the number is [`MAX_HIDDEN_AGE_NS`] old
    /// (every sample since was unread). A due frame that is a depth frame leaves the number
    /// until its own result is read.
    fn drop_old_number(&mut self, now_ns: i64, eligible: bool) {
        let unsampled_second = !eligible && self.sampler.interval_over(now_ns);
        let too_old = self
            .last_hidden
            .is_some_and(|sampled| now_ns.saturating_sub(sampled.at_ns) >= MAX_HIDDEN_AGE_NS);
        if unsampled_second || too_old {
            self.last_hidden = None;
        }
    }

    /// [`OcclusionQueries::plan_frame`] at the clock's now.
    pub(super) fn plan_frame_now(
        &mut self,
        eligible: bool,
        drawn_px: impl FnOnce() -> f64,
    ) -> Option<PassBQuery> {
        self.plan_frame(self.now_ns(), eligible, drawn_px)
    }

    fn query(&self, index: u32) -> PassBQuery {
        PassBQuery {
            pool: self.pool,
            index,
            flags: self.plan.control_flags(),
        }
    }

    /// Notes that slot `slot`'s command buffer, which resets the planned query and wrote it, was
    /// submitted: the query may be read once the slot's fence signals. Called only after the
    /// submit succeeded, so a slot whose submit failed is never read.
    pub(super) fn mark_submitted(&mut self, slot: usize) {
        if let Some(planned) = self.current.take() {
            self.pending[slot] = Some(planned);
        }
    }

    /// Takes slot `slot`'s result through `read`, which gets the query's index and returns the
    /// count of samples that passed. `read` is not called for a slot that was not submitted or was
    /// read already. A result that is not ready, or a read that fails, gives no number and the
    /// last number stays (while it is young). A result that is read but carries no number (an
    /// imprecise query that counted something) gives none too, and replaces the last number with
    /// none: it is the newer sample.
    fn collect(
        &mut self,
        slot: usize,
        read: impl FnOnce(u32) -> Result<u64, vk::Result>,
    ) -> Option<u64> {
        let planned = self.pending[slot].take()?;
        let passed = read(planned.index).ok()?;
        let hidden = hidden_pixels_of(planned.drawn_px, passed, self.plan.precision());
        self.last_hidden = hidden.map(|pixels| Sampled {
            pixels,
            at_ns: planned.at_ns,
        });
        hidden
    }

    /// Starts frame slot `slot` in `cmd`: takes the slot's last result, then records the reset of
    /// the query planned for this frame, if there is one. Called after `cmd` begins and before its
    /// render pass does.
    ///
    /// # Safety
    /// `device` is the pool's device; `cmd` is in the recording state, outside a render pass, on
    /// the graphics queue family; and slot `slot`'s fence was waited on, so the submission that
    /// wrote its query has finished.
    pub(super) unsafe fn start_frame(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        slot: usize,
    ) {
        let pool = self.pool;
        self.collect(slot, |index| {
            let mut data = [0_u64; 1];
            // SAFETY: a submission reset and recorded the query (`collect` calls this only for a
            // slot marked submitted, which happens after the submit succeeded), and the slot's
            // fence was waited on (this function's contract), so that submission has finished and
            // the result can be read without waiting; `data` holds the one 64-bit result that
            // `TYPE_64` asks for, at a stride of 8 bytes. A planned query is reset and then
            // begun and ended in its frame (`Closing::BeginAndEnd` covers a frame with no pass B
            // step), so after the fence its result is available; `NOT_READY` only comes from a
            // driver that reports one anyway, and `collect` gives no number for it.
            unsafe {
                device.get_query_pool_results(pool, index, &mut data, vk::QueryResultFlags::TYPE_64)
            }
            .map(|()| data[0])
        });
        if let Some(planned) = self.current {
            // SAFETY: `cmd` is recording outside a render pass (this function's contract). The
            // slot's last result was read above, before this command buffer is submitted, and the
            // query is not one another unread slot holds (`MAX_OCCLUSION_QUERIES` exceeds the
            // frames in flight), so the reset cannot run under a read.
            unsafe { device.cmd_reset_query_pool(cmd, pool, planned.index, 1) };
        }
    }

    /// Destroys the pool.
    ///
    /// # Safety
    /// `device` is the pool's device and no submission that uses the pool is pending: the device
    /// is idle.
    pub(super) unsafe fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: the device is idle (this function's contract), so no pending command buffer
        // refers to the pool.
        unsafe { device.destroy_query_pool(self.pool, None) };
        self.pool = vk::QueryPool::null();
    }
}

#[cfg(test)]
mod tests;
