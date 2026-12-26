//! The wanted present time of a frame (`VK_GOOGLE_display_timing`).
//!
//! A present that carries a `VkPresentTimesInfoGOOGLE` tells the compositor when its frame is
//! meant to be shown, so it holds the buffer until that refresh instead of showing it at the
//! first composition after the buffer is ready. The host sends the time with the frame
//! ([`Backend::draw_at`](crate::backend::Backend::draw_at)); this module decides whether a
//! present carries it. The decision is a pure function, tested without a device.
//!
//! A timestamp sticks to the window. Once one present has carried a time, Android's `Surface`
//! gives every later buffer of that window the same timestamp, as a time and not as "automatic",
//! until a present sets it again. So a present without a time of its own, after one that had
//! one, must say "automatic" ([`AUTO_PRESENT_TIME_NS`]); [`plan_present_time`] decides that.

use ash::vk;

use super::VulkanBackend;

/// The wanted time that puts the window's buffer timestamp back to automatic.
///
/// libvulkan (`SetSwapchainFrameTimestamp`) passes a non-zero `desiredPresentTime` to
/// `native_window_set_buffers_timestamp` after `static_cast<int64_t>`, and `system/window.h`
/// defines `NATIVE_WINDOW_TIMESTAMP_AUTO` as `(-9223372036854775807LL-1)`, which is `i64::MIN`:
/// the cast of `1 << 63`. `Surface` treats only that value as automatic. A driver that does not
/// cast it still shows the frame at once: SurfaceFlinger ignores a wanted time more than 1 s
/// ahead (`transactionReadyTimelineCheck`), and `1 << 63` ns is far beyond that.
pub(super) const AUTO_PRESENT_TIME_NS: u64 = 1 << 63;

/// What one present chains, and the state it leaves ([`plan_present_time`]).
#[derive(Clone, Copy, Debug)]
pub(super) struct PresentTimePlan {
    /// The entry of the present's `VkPresentTimesInfoGOOGLE`; `None` chains nothing.
    pub(super) time: Option<vk::PresentTimeGOOGLE>,
    /// Whether the window's buffer timestamp is set once this present has been queued.
    pub(super) window_timestamp_set: bool,
    /// The number the next present that chains an entry gives it.
    pub(super) next_present_id: u32,
}

/// What a present chains. `display_timing` is whether the device was made with the extension;
/// `desired_ns` the frame's wanted time (a time of 0 means none, as in the extension);
/// `window_timestamp_set` whether an earlier present left a time on the window; `present_id` the
/// application's number for the present (counted, never read back).
///
/// - Extension off: nothing, whatever the frame asks, and the state is as it was.
/// - A time: it is chained and the window's timestamp is set.
/// - No time, window timestamp set: [`AUTO_PRESENT_TIME_NS`] is chained and the flag clears.
/// - No time, window timestamp clear: nothing, as a present without the extension.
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

/// Chains `plan`'s entry, when it has one, to `present` through `times_info` (whose list holds
/// that entry).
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

/// What the backend keeps between presents: the number of the next present that chains an entry
/// (counted, never read back) and whether an earlier present left a wanted time on the window.
/// The window is the backend's, so a resize that makes a new swapchain keeps this.
#[derive(Debug, Default)]
pub(super) struct PresentTimeState {
    present_id: u32,
    window_timestamp_set: bool,
}

impl PresentTimeState {
    /// What the next present chains ([`plan_present_time`]); the state moves on to what the
    /// present leaves.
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
    /// What the present of the frame being drawn chains (`desired_ns`, from
    /// [`Draw::desired_present_ns`](super::frame::Draw::desired_present_ns)).
    pub(super) fn next_present_time(&mut self, desired_ns: Option<u64>) -> PresentTimePlan {
        self.present_times.next(self.gpu.display_timing, desired_ns)
    }
}

#[cfg(test)]
mod tests;
