//! Counts the pixels that the depth test hides, for
//! [`FrameReport::hidden_pixels`](crate::report::FrameReport::hidden_pixels).
//!
//! An occlusion query around pass B counts the samples that pass the test. The area pass B draws,
//! taken from the cost model, less that count is the hidden area. One depth frame a second is
//! measured.
//!
//! A slot's result is read after the fence wait when the slot is used again, and the read never
//! waits. The number is dropped when it is too old or no depth frame was drawn for a second.

use std::time::Instant;

use ash::vk;

use super::FRAMES_IN_FLIGHT;
use crate::draw_plan::{FrameLayout, PipelineRef, Step};
use crate::geometry::Size;
use crate::scene::Scene;

/// The occlusion query pool could not be made, so no hidden pixels are measured.
pub(super) const WARN_OCCLUSION_UNAVAILABLE: &str = "OcclusionPoolFailed";

/// Samples take the queries in turn.
pub(super) const MAX_OCCLUSION_QUERIES: u32 = 4;

const _: () = assert!(
    MAX_OCCLUSION_QUERIES > FRAMES_IN_FLIGHT,
    "a query a frame in flight has not read must not be reset by the next sample"
);

/// One frame a second is sampled.
pub(super) const OCCLUSION_SAMPLE_INTERVAL_NS: i64 = 1_000_000_000;

/// Drops a number when newer results stay unread.
const MAX_HIDDEN_AGE_NS: i64 = 2_000_000_000;

const _: () = assert!(
    MAX_HIDDEN_AGE_NS >= 2 * OCCLUSION_SAMPLE_INTERVAL_NS,
    "a number must outlive the next sample and its read"
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Precision {
    /// `occlusionQueryPrecise` is enabled, and the query counts the samples.
    Exact,
    /// The query only tells zero from non-zero.
    ZeroOrNonZero,
}

/// How the queries are made.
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

    /// `None` when the frame report is off, or without depth, since only depth frames have a pass
    /// B. `precise_enabled` is whether the device has `occlusionQueryPrecise` enabled.
    pub(super) fn for_device(report_on: bool, depth: bool, precise_enabled: bool) -> Option<Self> {
        (report_on && depth).then(|| {
            if precise_enabled {
                Self::exact()
            } else {
                Self::zero_or_non_zero()
            }
        })
    }

    /// `PRECISE` is allowed only with the device feature.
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

/// The part of `drawn_px`, the area pass B draws, that did not pass the depth test. The area is
/// continuous and `passed` counts samples, so the result is off by up to half a pixel per pixel of
/// edge.
///
/// A query that is not precise gives the whole area when nothing passed, and `None` otherwise.
pub(super) fn hidden_pixels_of(drawn_px: f64, passed: u64, precision: Precision) -> Option<u64> {
    let drawn = if drawn_px.is_finite() && drawn_px > 0.0 {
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

/// The area pass B draws for `scene`, before the depth test. The runs cost counts just that, since
/// it takes nothing off for what later interiors hide. An instance that was dropped from the ring
/// is counted too.
pub(super) fn pass_b_drawn_px(scene: &Scene, surface: Size) -> f64 {
    let cost = scene.cost_in_runs(surface);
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

/// Only a depth frame has a pass B, and the retention check's frames are not the app's.
pub(super) fn eligible_for_sample(layout: FrameLayout, app_frame: bool) -> bool {
    app_frame && layout == FrameLayout::Depth
}

/// Decides when to sample. A frame that is not eligible does not use up the second.
#[derive(Debug, Default)]
pub(super) struct Sampler {
    last_ns: Option<i64>,
}

impl Sampler {
    pub(super) fn due(&mut self, now_ns: i64, eligible: bool) -> bool {
        let due = eligible && self.interval_over(now_ns);
        if due {
            self.last_ns = Some(now_ns);
        }
        due
    }

    pub(super) fn interval_over(&self, now_ns: i64) -> bool {
        self.last_ns
            .is_none_or(|last| now_ns.saturating_sub(last) >= OCCLUSION_SAMPLE_INTERVAL_NS)
    }
}

/// One query of the pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PassBQuery {
    pool: vk::QueryPool,
    index: u32,
    flags: vk::QueryControlFlags,
}

impl PassBQuery {
    /// # Safety
    /// `device` is the pool's device. `cmd` is recording inside a render pass, and the query was
    /// reset earlier in `cmd`, outside a render pass, and is not active.
    pub(super) unsafe fn begin(self, device: &ash::Device, cmd: vk::CommandBuffer) {
        // SAFETY: this function's contract. `flags` has `PRECISE` only when the feature is enabled
        // (`OcclusionPlan::control_flags`).
        unsafe { device.cmd_begin_query(cmd, self.pool, self.index, self.flags) };
    }

    /// # Safety
    /// `device` is the pool's device, and the query was begun in the render pass that `cmd` is
    /// recording.
    unsafe fn end(self, device: &ash::Device, cmd: vk::CommandBuffer) {
        // SAFETY: this function's contract.
        unsafe { device.cmd_end_query(cmd, self.pool, self.index) };
    }
}

/// What is left to record for a frame's query after its steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Closing<Q> {
    /// The frame has no query.
    Nothing,
    /// The query was begun.
    End(Q),
    /// No step belonged to pass B. The query is begun and ended empty, so that its result becomes
    /// available.
    BeginAndEnd(Q),
}

impl Closing<PassBQuery> {
    /// # Safety
    /// `device` is the pool's device. `cmd` is recording inside the render pass, after the last
    /// draw. The query was reset in `cmd` before the render pass, and it was begun only if `self`
    /// is [`Closing::End`].
    pub(super) unsafe fn record(self, device: &ash::Device, cmd: vk::CommandBuffer) {
        // SAFETY: this function's contract.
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

/// Finds the place of a query in a frame's steps: before the first pipeline of pass B and after the
/// last step.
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

    /// The query to begin before `step`, if it starts pass B.
    pub(super) fn before(&mut self, step: &Step) -> Option<Q> {
        let query = self.query?;
        if self.begun || !starts_pass_b(step) {
            return None;
        }
        self.begun = true;
        Some(query)
    }

    pub(super) fn finish(self) -> Closing<Q> {
        match (self.query, self.begun) {
            (None, _) => Closing::Nothing,
            (Some(query), true) => Closing::End(query),
            (Some(query), false) => Closing::BeginAndEnd(query),
        }
    }
}

/// In a depth frame every pipeline but the flat one belongs to pass B.
fn starts_pass_b(step: &Step) -> bool {
    matches!(
        step,
        Step::Bind { pipeline, .. } if !matches!(pipeline, PipelineRef::Opaque(_))
    )
}

/// A query and the area pass B draws in its frame, kept until the result is read.
#[derive(Clone, Copy, Debug)]
struct Planned {
    index: u32,
    drawn_px: f64,
    at_ns: i64,
}

/// A number that was read, with the time of its frame.
#[derive(Clone, Copy, Debug)]
struct Sampled {
    pixels: u64,
    at_ns: i64,
}

pub(super) struct OcclusionQueries {
    pool: vk::QueryPool,
    plan: OcclusionPlan,
    epoch: Instant,
    sampler: Sampler,
    /// The query of the next sample.
    next: u32,
    /// The query of the frame being recorded.
    current: Option<Planned>,
    /// The query that a slot's submission wrote, until it is read.
    pending: [Option<Planned>; FRAMES_IN_FLIGHT as usize],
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

    fn from_pool(pool: Result<vk::QueryPool, vk::Result>, plan: OcclusionPlan) -> Option<Self> {
        pool.ok().map(|pool| Self::with_pool(pool, plan))
    }

    /// `None` when the device could not make the pool.
    ///
    /// # Safety
    /// `device` is valid, and has `occlusionQueryPrecise` enabled when `plan` is precise.
    pub(super) unsafe fn new(device: &ash::Device, plan: OcclusionPlan) -> Option<Self> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::OCCLUSION)
            .query_count(MAX_OCCLUSION_QUERIES);
        // SAFETY: `device` is valid (caller).
        let pool = unsafe { device.create_query_pool(&info, None) };
        Self::from_pool(pool, plan)
    }

    /// The hidden pixels of the last frame that was read, unless the number is too old. `None` also
    /// when a query that is not precise counted something.
    pub(super) fn last_hidden(&self) -> Option<u64> {
        self.last_hidden.map(|sampled| sampled.pixels)
    }

    fn now_ns(&self) -> i64 {
        i64::try_from(self.epoch.elapsed().as_nanos()).unwrap_or(i64::MAX)
    }

    /// The query for the next frame, when a sample is due and the frame is `eligible`. `drawn_px`
    /// prices the frame and is called only then.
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

    /// Drops a number that no longer describes what is drawn: no depth frame came for a second, or
    /// no newer result could be read.
    fn drop_old_number(&mut self, now_ns: i64, eligible: bool) {
        let unsampled_second = !eligible && self.sampler.interval_over(now_ns);
        let too_old = self
            .last_hidden
            .is_some_and(|sampled| now_ns.saturating_sub(sampled.at_ns) >= MAX_HIDDEN_AGE_NS);
        if unsampled_second || too_old {
            self.last_hidden = None;
        }
    }

    /// [`OcclusionQueries::plan_frame`] at the current time.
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

    /// Slot `slot` was submitted, so its query may be read once its fence has signalled.
    pub(super) fn mark_submitted(&mut self, slot: usize) {
        if let Some(planned) = self.current.take() {
            self.pending[slot] = Some(planned);
        }
    }

    /// Reads slot `slot` through `read`, which gets the index of the query. A slot without an
    /// unread query gives `None`. A failed read keeps the last number, while a result without a
    /// number clears it.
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

    /// Reads the slot's last result and resets the query planned for this frame.
    ///
    /// # Safety
    /// `device` is the pool's device. `cmd` is recording outside a render pass on the graphics
    /// queue family. Slot `slot`'s fence was waited on.
    pub(super) unsafe fn start_frame(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        slot: usize,
    ) {
        let pool = self.pool;
        self.collect(slot, |index| {
            let mut data = [0_u64; 1];
            // SAFETY: the slot was submitted (`collect`) and its fence waited on, so the result is
            // ready. `data` has room for one 64-bit result.
            unsafe {
                device.get_query_pool_results(pool, index, &mut data, vk::QueryResultFlags::TYPE_64)
            }
            .map(|()| data[0])
        });
        if let Some(planned) = self.current {
            // SAFETY: `cmd` is recording outside a render pass. No unread slot has this query,
            // since the pool has more queries than there are frames in flight.
            unsafe { device.cmd_reset_query_pool(cmd, pool, planned.index, 1) };
        }
    }

    /// # Safety
    /// `device` is the pool's device, and it is idle.
    pub(super) unsafe fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: the device is idle.
        unsafe { device.destroy_query_pool(self.pool, None) };
        self.pool = vk::QueryPool::null();
    }
}

#[cfg(test)]
mod tests;
