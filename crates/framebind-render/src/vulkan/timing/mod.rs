//! The GPU time of each frame, from a timestamp at its start and one after its render pass.
//!
//! A slot's result is read after the fence wait when the slot is used again, so it is
//! `FRAMES_IN_FLIGHT` draws old. The read never waits. When there is no new number, the last one
//! stays. The span can include the wait for the swapchain image, since the submit waits for it only
//! at the colour attachment output stage.

use ash::vk;

use super::FRAMES_IN_FLIGHT;

/// The timestamp pool could not be made, so no GPU time is measured.
pub(super) const WARN_TIMING_UNAVAILABLE: &str = "TimestampPoolFailed";

/// The start and the end.
const QUERIES_PER_FRAME: u32 = 2;

pub(super) const MAX_TIMESTAMP_QUERIES: u32 = QUERIES_PER_FRAME * FRAMES_IN_FLIGHT;

/// How the device's ticks become time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TimestampClock {
    valid_bits: u32,
    period_ns: f32,
}

impl TimestampClock {
    /// `valid_bits` is the queue family's `timestampValidBits`, `period_ns` the device's
    /// `timestampPeriod`. `None` when `measure` is off or the device has no usable timestamps.
    pub(super) fn for_device(measure: bool, valid_bits: u32, period_ns: f32) -> Option<Self> {
        let usable = measure && valid_bits > 0 && period_ns.is_finite() && period_ns > 0.0;
        usable.then_some(Self {
            valid_bits,
            period_ns,
        })
    }

    /// The counter wraps within its valid bits, and the bits above are undefined.
    pub(super) fn elapsed_ns(self, begin: u64, end: u64) -> u64 {
        let mask = if self.valid_bits >= u64::BITS {
            u64::MAX
        } else {
            (1_u64 << self.valid_bits) - 1
        };
        let ticks = (end & mask).wrapping_sub(begin & mask) & mask;
        // `f64` is exact up to 53 bits. What a longer counter loses is below a nanosecond.
        (ticks as f64 * f64::from(self.period_ns)).round() as u64
    }
}

/// The start timestamp. The end follows it.
fn first_query(slot: usize) -> u32 {
    QUERIES_PER_FRAME * slot as u32
}

pub(super) struct GpuTimer {
    pool: vk::QueryPool,
    clock: TimestampClock,
    /// Whether a submission wrote the slot's queries and they were not read since.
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

    fn from_pool(pool: Result<vk::QueryPool, vk::Result>, clock: TimestampClock) -> Option<Self> {
        pool.ok().map(|pool| Self::with_pool(pool, clock))
    }

    /// `None` when the device could not make the pool.
    ///
    /// # Safety
    /// `device` is valid, and its queue family has valid timestamp bits.
    pub(super) unsafe fn new(device: &ash::Device, clock: TimestampClock) -> Option<Self> {
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(MAX_TIMESTAMP_QUERIES);
        // SAFETY: `device` is valid (caller).
        let pool = unsafe { device.create_query_pool(&info, None) };
        Self::from_pool(pool, clock)
    }

    /// The last GPU time that was read, in nanoseconds.
    pub(super) fn last_ns(&self) -> Option<u64> {
        self.last_ns
    }

    /// Slot `slot` was submitted, so its queries may be read once its fence has signalled.
    pub(super) fn mark_submitted(&mut self, slot: usize) {
        self.submitted[slot] = true;
    }

    /// Reads slot `slot` through `read`, which gets the slot's first query. A slot that was not
    /// submitted, or was read already, gives `None`.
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

    /// Reads the slot's last result and records the start timestamp of its next one.
    ///
    /// # Safety
    /// `device` is the pool's device. `cmd` is recording outside a render pass on a queue family
    /// with valid timestamp bits. Slot `slot`'s fence was waited on.
    pub(super) unsafe fn start_frame(
        &mut self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        slot: usize,
    ) {
        // SAFETY: this function's contract.
        unsafe { self.start_span(device, cmd, slot, vk::PipelineStageFlags::TOP_OF_PIPE) };
    }

    /// Takes slot `slot`'s last result, once.
    ///
    /// # Safety
    /// `device` is the pool's device, and slot `slot`'s fence was waited on.
    pub(super) unsafe fn read(&mut self, device: &ash::Device, slot: usize) -> Option<u64> {
        let pool = self.pool;
        self.collect(slot, |first| {
            let mut data = [0_u64; 2];
            // SAFETY: the slot was submitted (`collect`) and its fence waited on, so the results
            // are ready. `data` has room for two 64-bit results.
            unsafe {
                device.get_query_pool_results(pool, first, &mut data, vk::QueryResultFlags::TYPE_64)
            }
            .map(|()| data)
        })
    }

    /// [`GpuTimer::start_frame`], with the start timestamp taken after `stage` of the commands
    /// before it.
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
        // SAFETY: `cmd` is recording outside a render pass, and the reset comes before the write.
        // The last result was read above.
        unsafe {
            device.cmd_reset_query_pool(cmd, pool, first, QUERIES_PER_FRAME);
            device.cmd_write_timestamp(cmd, stage, pool, first);
        }
    }

    /// Records the end timestamp of slot `slot`.
    ///
    /// # Safety
    /// `device` is the pool's device. `cmd` is recording outside a render pass, after
    /// [`GpuTimer::start_frame`] of the same slot.
    pub(super) unsafe fn end_frame(
        &self,
        device: &ash::Device,
        cmd: vk::CommandBuffer,
        slot: usize,
    ) {
        // SAFETY: `cmd` is recording outside a render pass, and the query was reset earlier in it.
        unsafe {
            device.cmd_write_timestamp(
                cmd,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                self.pool,
                first_query(slot) + 1,
            );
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
