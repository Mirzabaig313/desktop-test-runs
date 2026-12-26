//! GPU time per frame from two Vulkan timestamps: one before the frame's first command and one
//! after its render pass, written by the frame's own command buffer. The pool holds
//! [`QUERIES_PER_FRAME`] queries for each frame in flight, so [`MAX_TIMESTAMP_QUERIES`] in all.
//!
//! The pool exists only when the backend is told to measure and the device can give a time: the
//! queue family has valid timestamp bits and the device reports a positive tick period
//! ([`TimestampClock::for_device`]). Otherwise there is no pool, and no command differs from
//! a backend that never heard of timestamps.
//!
//! Slot `fi`'s result is read when frame `fi` is recorded again, after that frame's fence wait,
//! so the number is the GPU time of the frame submitted `FRAMES_IN_FLIGHT` draws earlier. The
//! read never waits: a result that is not ready, a slot that was never submitted and a failed
//! read all give no number, and the last number stays. A slot's queries may be read only after
//! a submission reset and wrote them, which [`GpuTimer::mark_submitted`] tracks.
//!
//! The span starts when the frame's command buffer starts, not when its render pass does. The
//! submit makes the buffer wait for the swapchain image only at the colour attachment output
//! stage, so the time the GPU spends waiting for the image can fall inside the span.
//!
//! The decoding (the valid bits, the wrap, ticks to nanoseconds, the slot state) is pure and
//! tested; the Vulkan calls run only on a device.

use ash::vk;

use super::FRAMES_IN_FLIGHT;

/// Reported when the timestamp pool could not be made: the backend draws without timing.
pub(super) const WARN_TIMING_UNAVAILABLE: &str = "TimestampPoolFailed";

/// Timestamps a frame writes: the start and the end.
const QUERIES_PER_FRAME: u32 = 2;

/// Size of the timestamp query pool: two timestamps for each frame in flight. A frame whose
/// slot has no pool writes none.
pub(super) const MAX_TIMESTAMP_QUERIES: u32 = QUERIES_PER_FRAME * FRAMES_IN_FLIGHT;

/// How the device's timestamp ticks become time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TimestampClock {
    valid_bits: u32,
    period_ns: f32,
}

impl TimestampClock {
    /// The clock of a device that can give times, when `measure` is set: `valid_bits` is the
    /// queue family's `timestampValidBits` and `period_ns` the device's `timestampPeriod`.
    /// `None` when `measure` is false, when no bit is valid or when the period is not a
    /// positive number.
    pub(super) fn for_device(measure: bool, valid_bits: u32, period_ns: f32) -> Option<Self> {
        let usable = measure && valid_bits > 0 && period_ns.is_finite() && period_ns > 0.0;
        usable.then_some(Self {
            valid_bits,
            period_ns,
        })
    }

    /// The nanoseconds from timestamp `begin` to timestamp `end`: only the valid bits count
    /// (the others are undefined), the counter wraps inside them, and ticks become time by the
    /// period, rounded to the nearest.
    pub(super) fn elapsed_ns(self, begin: u64, end: u64) -> u64 {
        let mask = if self.valid_bits >= u64::BITS {
            u64::MAX
        } else {
            (1_u64 << self.valid_bits) - 1
        };
        let ticks = (end & mask).wrapping_sub(begin & mask) & mask;
        // f64 holds every tick count a 53-bit counter can reach; a wider one loses its lowest
        // bits, which is below a nanosecond for any real period.
        (ticks as f64 * f64::from(self.period_ns)).round() as u64
    }
}

/// The first query of frame slot `slot`: its start timestamp, then its end timestamp.
fn first_query(slot: usize) -> u32 {
    QUERIES_PER_FRAME * slot as u32
}

/// The timestamp pool and what is known of each slot's queries.
pub(super) struct GpuTimer {
    pool: vk::QueryPool,
    clock: TimestampClock,
    /// Per frame slot: a submission reset and wrote its queries, and they were not read since.
    submitted: [bool; FRAMES_IN_FLIGHT as usize],
    last_ns: Option<u64>,
}

impl GpuTimer {
    fn with_pool(pool: vk::QueryPool, clock: TimestampClock) -> Self {
        Self {
            pool,
            clock,
            submitted: [false; FRAMES_IN_FLIGHT as usize],
            last_ns: None,
        }
    }

    /// The timer over the result of making the pool. `None` when the pool could not be made:
    /// timing is an aid, and the backend draws without it.
    fn from_pool(pool: Result<vk::QueryPool, vk::Result>, clock: TimestampClock) -> Option<Self> {
        pool.ok().map(|pool| Self::with_pool(pool, clock))
    }

    /// Creates the pool; `None` when the device could not make it.
    ///
    /// # Safety
    /// `device` is valid, and the queue family it draws on has valid timestamp bits (`clock`
    /// exists only then).
    pub(super) unsafe fn new(device: &ash::Device, clock: TimestampClock) -> Option<Self> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(MAX_TIMESTAMP_QUERIES);
        // SAFETY: `device` is valid (caller) and `info` outlives the call; a timestamp pool
        // needs no device feature.
        let pool = unsafe { device.create_query_pool(&info, None) };
        Self::from_pool(pool, clock)
    }

    /// The GPU time of the last frame whose result was read, in nanoseconds; `None` before
    /// the first.
    pub(super) fn last_ns(&self) -> Option<u64> {
        self.last_ns
    }

    /// Notes that slot `slot`'s command buffer, which resets its queries and writes both
    /// timestamps, was submitted: the queries may be read once the slot's fence signals. Called
    /// only after the submit succeeded, so a slot whose submit failed is never read.
    pub(super) fn mark_submitted(&mut self, slot: usize) {
        self.submitted[slot] = true;
    }

    /// Takes slot `slot`'s result through `read`, which gets the slot's first query and returns
    /// its two timestamps. `read` is not called for a slot that was not submitted or was read
    /// already. A result that is not ready, or a read that fails, gives no number; the last
    /// number stays in every such case.
    fn collect(
        &mut self,
        slot: usize,
        read: impl FnOnce(u32) -> Result<[u64; 2], vk::Result>,
    ) -> Option<u64> {
        if !std::mem::take(&mut self.submitted[slot]) {
            return None;
        }
        let [begin, end] = read(first_query(slot)).ok()?;
        let ns = self.clock.elapsed_ns(begin, end);
        self.last_ns = Some(ns);
        Some(ns)
    }

    /// Starts frame slot `slot` in `cmd`: takes the slot's last result, then records the reset
    /// of its two queries and the start timestamp. Called right after `cmd` begins, so the
    /// span covers the frame's uploads too, unless the frame draws a glass backdrop: its uploads then run in
    /// the command buffer before `cmd`.
    ///
    /// # Safety
    /// `device` is the pool's device; `cmd` is in the recording state, outside a render pass,
    /// on a queue family with valid timestamp bits; and slot `slot`'s fence was waited on, so
    /// the submission that wrote its queries has finished.
    pub(super) unsafe fn start_frame(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        slot: usize,
    ) {
        // SAFETY: this function's contract.
        unsafe { self.start_span(device, cmd, slot, vk::PipelineStageFlags::TOP_OF_PIPE) };
    }

    /// Takes slot `slot`'s last result, once; `None` when it has none.
    ///
    /// # Safety
    /// `device` is the pool's device, and slot `slot`'s fence was waited on, so the submission that
    /// wrote its queries has finished.
    pub(super) unsafe fn read(&mut self, device: &ash::Device, slot: usize) -> Option<u64> {
        let pool = self.pool;
        self.collect(slot, |first| {
            let mut data = [0_u64; 2];
            // SAFETY: a submission reset and wrote the slot's queries (`collect` calls this only
            // for a slot marked submitted, which happens after the submit succeeded), and the
            // slot's fence was waited on (this function's contract), so that submission has
            // finished and the results can be read without waiting; `data` holds the pair's two 64-bit results, which `TYPE_64`
            // asks for, at a stride of 8 bytes.
            unsafe {
                device.get_query_pool_results(pool, first, &mut data, vk::QueryResultFlags::TYPE_64)
            }
            .map(|()| data)
        })
    }

    /// [`GpuTimer::start_frame`] with the start timestamp written once every command before it has
    /// completed `stage`.
    ///
    /// # Safety
    /// As [`GpuTimer::start_frame`].
    pub(super) unsafe fn start_span(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        slot: usize,
        stage: vk::PipelineStageFlags,
    ) {
        // SAFETY: this function's contract.
        unsafe { self.read(device, slot) };
        let (pool, first) = (self.pool, first_query(slot));
        // SAFETY: `cmd` is recording outside a render pass (this function's contract), and
        // the reset is recorded before the write. The slot's last result was read above,
        // before this command buffer is submitted, so its reset cannot run under that read.
        unsafe {
            device.cmd_reset_query_pool(cmd, pool, first, QUERIES_PER_FRAME);
            device.cmd_write_timestamp(cmd, stage, pool, first);
        }
    }

    /// Records slot `slot`'s end timestamp, after the render pass.
    ///
    /// # Safety
    /// `device` is the pool's device, `cmd` is recording outside a render pass, and
    /// [`GpuTimer::start_frame`] recorded the slot's reset into `cmd` before.
    pub(super) unsafe fn end_frame(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        slot: usize,
    ) {
        // SAFETY: `cmd` is recording outside a render pass and the query was reset earlier in
        // it (this function's contract).
        unsafe {
            device.cmd_write_timestamp(
                cmd,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                self.pool,
                first_query(slot) + 1,
            );
        }
    }

    /// Destroys the pool.
    ///
    /// # Safety
    /// `device` is the pool's device and no submission that uses the pool is pending: the
    /// device is idle.
    pub(super) unsafe fn destroy(&mut self, device: &ash::Device) {
        // SAFETY: the device is idle (this function's contract), so no pending command buffer
        // refers to the pool.
        unsafe { device.destroy_query_pool(self.pool, None) };
        self.pool = vk::QueryPool::null();
    }
}

#[cfg(test)]
mod tests;
