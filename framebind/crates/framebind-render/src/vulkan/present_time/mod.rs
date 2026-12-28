//! The time at which a frame should be shown (`VK_GOOGLE_display_timing`).
//!
//! The compositor holds such a frame until that refresh. A time sticks to the window: Android's
//! `Surface` gives it to every later buffer until a present sets another. So a present without a
//! time, after one that had one, must reset it with [`AUTO_PRESENT_TIME_NS`].

use ash::vk;

use super::VulkanBackend;

/// Resets the window's time to automatic. Android casts the value to `i64`, and `i64::MIN` is
/// `NATIVE_WINDOW_TIMESTAMP_AUTO`. Without the cast it is a time far in the future, which
/// SurfaceFlinger ignores.
pub(super) const AUTO_PRESENT_TIME_NS: u64 = 1 << 63;

/// What one present chains, and the state after it.
#[derive(Clone, Copy, Debug)]
pub(super) struct PresentTimePlan {
    /// `None` chains nothing.
    pub(super) time: Option<vk::PresentTimeGOOGLE>,
    /// Whether the window has a time after this present.
    pub(super) window_timestamp_set: bool,
    /// The number for the next present that chains a time.
    pub(super) next_present_id: u32,
}

/// Decides what a present chains. `display_timing` is whether the device has the extension, and a
/// `desired_ns` of 0 means none. `present_id` is counted but never read back.
pub(super) fn plan_present_time(
    display_timing: bool,
    desired_ns: Option<u64>,
    window_timestamp_set: bool,
    present_id: u32,
) -> PresentTimePlan {
    let untouched = PresentTimePlan {
        time: None,
        window_timestamp_set,
        next_present_id: present_id,
    };
    if !display_timing {
        return untouched;
    }
    let Some(desired_present_time) = desired_ns.filter(|&ns| ns != 0) else {
        if !window_timestamp_set {
            return untouched;
        }
        return PresentTimePlan {
            time: Some(vk::PresentTimeGOOGLE {
                present_id,
                desired_present_time: AUTO_PRESENT_TIME_NS,
            }),
            window_timestamp_set: false,
            next_present_id: present_id.wrapping_add(1),
        };
    };
    PresentTimePlan {
        time: Some(vk::PresentTimeGOOGLE {
            present_id,
            desired_present_time,
        }),
        window_timestamp_set: true,
        next_present_id: present_id.wrapping_add(1),
    }
}

/// Chains the time of `plan`, which `times_info` holds.
pub(super) fn chain_present_time<'a>(
    present: vk::PresentInfoKHR<'a>,
    times_info: &'a mut vk::PresentTimesInfoGOOGLE<'_>,
    plan: &PresentTimePlan,
) -> vk::PresentInfoKHR<'a> {
    if plan.time.is_some() {
        present.push_next(times_info)
    } else {
        present
    }
}

/// What is kept between presents. It belongs to the window, so it outlives a swapchain.
#[derive(Debug, Default)]
pub(super) struct PresentTimeState {
    present_id: u32,
    window_timestamp_set: bool,
}

impl PresentTimeState {
    /// What the next present chains.
    pub(super) fn next(
        &mut self,
        display_timing: bool,
        desired_ns: Option<u64>,
    ) -> PresentTimePlan {
        let plan = plan_present_time(
            display_timing,
            desired_ns,
            self.window_timestamp_set,
            self.present_id,
        );
        self.window_timestamp_set = plan.window_timestamp_set;
        self.present_id = plan.next_present_id;
        plan
    }
}

impl VulkanBackend {
    pub(super) fn next_present_time(&mut self, desired_ns: Option<u64>) -> PresentTimePlan {
        self.present_times.next(self.gpu.display_timing, desired_ns)
    }
}

#[cfg(test)]
mod tests;
