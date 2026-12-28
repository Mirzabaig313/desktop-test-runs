//! Present fences (`VK_EXT_swapchain_maintenance1`) and the replaced swapchains that wait for them.
//!
//! `vkDeviceWaitIdle` does not tell whether the presentation engine is done with a swapchain. So
//! each present carries a fence from a fixed pool, and a replaced swapchain is destroyed only after
//! the fences of its own presents have signalled. It takes its fences along into a queue, so it
//! never waits for a newer present.
//!
//! A swapchain whose fence does not signal within `WAIT_TIMEOUT_NS` is leaked, and the backend's
//! drop then leaks the device. When no fence is free, the present goes without one, and its
//! swapchain is replaced after a device wait, as on a device without the extension.

use ash::vk;

use super::{
    FRAMES_IN_FLIGHT, Teardown, WARN_PRESENT_FENCES_EMPTY, WARN_RETIRED_SWAPCHAIN_LEAK,
    teardown_after,
};

mod gpu;

pub(super) use self::gpu::create_pool;

/// The most replaced swapchains that wait at a time. One more settles the oldest first.
pub(super) const MAX_RETIRED_SWAPCHAINS: usize = 4;

/// Enough for the live swapchain and every waiting one.
pub(super) const MAX_PRESENT_FENCES: usize = 10;

/// One for each frame in flight.
const MAX_FENCES_PER_SWAPCHAIN: usize = FRAMES_IN_FLIGHT as usize;

const _: () = assert!(
    MAX_PRESENT_FENCES == (MAX_RETIRED_SWAPCHAINS + 1) * MAX_FENCES_PER_SWAPCHAIN,
    "the pool covers the live swapchain and every queued entry"
);

/// The device calls of [`PresentFences`] and [`release_unpresented`].
pub(super) trait PresentFenceOps {
    /// A replaced swapchain.
    type Retired;

    /// Does not wait. A failed query counts as not signalled.
    fn is_signalled(&mut self, fence: vk::Fence) -> bool;
    /// Waits at most `WAIT_TIMEOUT_NS`.
    fn wait(&mut self, fence: vk::Fence) -> Result<(), vk::Result>;
    fn reset(&mut self, fence: vk::Fence) -> Result<(), vk::Result>;
    fn wait_idle(&mut self) -> Result<(), vk::Result>;
    /// # Safety
    /// The device and the presentation engine are done with `retired`. For a present that had no
    /// fence, `Swapchain::destroy` says what is assumed.
    unsafe fn destroy(&mut self, retired: Self::Retired);
    /// Forgets `retired`, which the presentation engine may still use.
    fn leak(&mut self, retired: Self::Retired);
    /// # Safety
    /// No present or submission uses `fence`.
    unsafe fn destroy_fence(&mut self, fence: vk::Fence);
    fn warn(&mut self, kind: &'static str);
    fn has_swapchain(&self) -> bool;
    /// Gives an acquired image back without presenting it (`vkReleaseSwapchainImagesEXT`). Needs a
    /// live swapchain.
    fn release_image(&mut self, image: u32) -> Result<(), vk::Result>;
    /// Submits an empty batch that waits on frame `frame`'s `image_available` semaphore and signals
    /// its `in_flight` fence.
    ///
    /// # Safety
    /// An acquire signalled the semaphore, no submission has waited on it, and the fence is not
    /// pending.
    unsafe fn signal_slot_after_acquire(&mut self, frame: usize) -> Result<(), vk::Result>;
    /// Waits for frame `frame`'s `in_flight` fence, at most `WAIT_TIMEOUT_NS`.
    fn wait_slot(&mut self, frame: usize) -> Result<(), vk::Result>;
}

/// Puts back an image that was acquired but never presented. The semaphore of the acquire is
/// consumed first, since the specification does not say whether its pending signal survives the
/// release. All steps run, and the first error is returned.
///
/// # Safety
/// `image` was acquired with frame `frame`'s semaphore, and the frame's submit failed.
pub(super) unsafe fn release_unpresented(
    ops: &mut impl PresentFenceOps,
    frame: usize,
    image: u32,
) -> Result<(), vk::Result> {
    // SAFETY: this function's contract. The failed submit left the fence unused.
    let consumed = unsafe { ops.signal_slot_after_acquire(frame) };
    // Nothing was submitted, so there is nothing to wait for.
    let waited = if consumed.is_ok() {
        ops.wait_slot(frame)
    } else {
        Ok(())
    };
    let released = if ops.has_swapchain() {
        ops.release_image(image)
    } else {
        Err(vk::Result::ERROR_OUT_OF_DATE_KHR)
    };
    consumed.and(waited).and(released)
}

/// The fences of one swapchain's presents, oldest first.
#[derive(Clone, Copy, Default)]
struct FenceList {
    fences: [vk::Fence; MAX_FENCES_PER_SWAPCHAIN],
    len: usize,
}

impl FenceList {
    fn is_full(&self) -> bool {
        self.len == MAX_FENCES_PER_SWAPCHAIN
    }

    fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn as_slice(&self) -> &[vk::Fence] {
        &self.fences[..self.len]
    }

    /// `false` when the list is full. The callers keep it below its bound.
    fn push(&mut self, fence: vk::Fence) -> bool {
        let Some(slot) = self.fences.get_mut(self.len) else {
            return false;
        };
        *slot = fence;
        self.len += 1;
        true
    }

    fn oldest(&self) -> Option<vk::Fence> {
        self.as_slice().first().copied()
    }

    fn pop_oldest(&mut self) {
        if self.len == 0 {
            return;
        }
        self.fences.copy_within(1..self.len, 0);
        self.len -= 1;
    }
}

/// Fences ready for the next present.
struct FencePool {
    free: [vk::Fence; MAX_PRESENT_FENCES],
    len: usize,
}

impl FencePool {
    fn take(&mut self) -> Option<vk::Fence> {
        self.len = self.len.checked_sub(1)?;
        Some(self.free[self.len])
    }

    /// `false` when the pool is full. It has room for every fence, so this one came back twice.
    fn give(&mut self, fence: vk::Fence) -> bool {
        let Some(slot) = self.free.get_mut(self.len) else {
            return false;
        };
        *slot = fence;
        self.len += 1;
        true
    }
}

/// Whether a failed present left its fence unused. After an out-of-memory error the call had no
/// effect. After an out-of-date or lost surface the present still counts as queued, and the
/// specification does not say whether its fence signals.
fn present_left_fence_unused(result: Result<bool, vk::Result>) -> bool {
    matches!(
        result,
        Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY)
    )
}

/// A replaced swapchain that waits for its fences.
struct Retired<R> {
    retired: R,
    fences: FenceList,
    /// A present had no fence, so the device is waited for too.
    device_wait: bool,
}

/// The fences of a backend. `R` is what is left of a replaced swapchain.
pub(super) struct PresentFences<R> {
    pool: FencePool,
    live: FenceList,
    /// A present of the live swapchain had no fence.
    live_device_wait: bool,
    retired: Vec<Retired<R>>,
    /// The backend's drop must leak the device: a swapchain was leaked or a fence was lost.
    leaked: bool,
}

impl<R> PresentFences<R> {
    /// `fences` are unsignalled. Those past [`MAX_PRESENT_FENCES`] are ignored.
    pub(super) fn new(fences: &[vk::Fence]) -> Self {
        let mut pool = FencePool {
            free: [vk::Fence::null(); MAX_PRESENT_FENCES],
            len: 0,
        };
        for &fence in fences.iter().take(MAX_PRESENT_FENCES) {
            let kept = pool.give(fence);
            debug_assert!(kept, "the pool has room for every fence offered");
        }
        Self {
            pool,
            live: FenceList::default(),
            live_device_wait: false,
            retired: Vec::with_capacity(MAX_RETIRED_SWAPCHAINS),
            leaked: false,
        }
    }

    /// The fence for the next present of the live swapchain. `None` when the pool is empty, or when
    /// the swapchain holds its most fences and the oldest did not signal in time. That counts one
    /// warning per swapchain. Also destroys the replaced swapchains that are ready.
    pub(super) fn take_for_present(
        &mut self,
        ops: &mut impl PresentFenceOps<Retired = R>,
    ) -> Option<vk::Fence> {
        self.settle_signalled(ops);
        if self.live.is_full() {
            self.recycle_oldest(ops);
        }
        let fence = if self.live.is_full() {
            None
        } else {
            self.pool.take()
        };
        if fence.is_none() && !self.live_device_wait {
            self.live_device_wait = true;
            ops.warn(WARN_PRESENT_FENCES_EMPTY);
        }
        fence
    }

    /// Records the fence a present carried and what the present returned.
    pub(super) fn presented(&mut self, fence: Option<vk::Fence>, result: Result<bool, vk::Result>) {
        let Some(fence) = fence else {
            return;
        };
        if present_left_fence_unused(result) {
            self.give_back(fence);
        } else if !self.live.push(fence) {
            // The fence is lost and may be pending, so the device must not be destroyed.
            self.live_device_wait = true;
            self.leaked = true;
        }
    }

    /// `fence` is signalled and reset, or was never used.
    fn give_back(&mut self, fence: vk::Fence) {
        if !self.pool.give(fence) {
            self.leaked = true;
        }
    }

    /// Replaces the live swapchain. It is destroyed at once when no present is outstanding, and
    /// otherwise waits in the queue for its fences.
    ///
    /// # Safety
    /// No submission that refers to `retired` is pending, and every present of it went through
    /// [`Self::take_for_present`] and [`Self::presented`].
    pub(super) unsafe fn retire(
        &mut self,
        retired: R,
        ops: &mut impl PresentFenceOps<Retired = R>,
    ) {
        let entry = Retired {
            retired,
            fences: std::mem::take(&mut self.live),
            device_wait: std::mem::take(&mut self.live_device_wait),
        };
        if entry.device_wait || entry.fences.is_empty() {
            // SAFETY: this function's contract. `settle` waits for what is outstanding.
            unsafe { self.settle(entry, ops) };
            return;
        }
        if self.retired.len() == MAX_RETIRED_SWAPCHAINS {
            let oldest = self.retired.remove(0);
            // SAFETY: the entry was queued under this function's contract.
            unsafe { self.settle(oldest, ops) };
        }
        self.retired.push(entry);
    }

    /// Waits for every fence, each at most `WAIT_TIMEOUT_NS`, and stops at the first that does not
    /// signal. The backend's drop, which runs on the UI thread, can wait here for up to
    /// [`MAX_PRESENT_FENCES`] fences.
    pub(super) fn wait_for_all(&mut self, ops: &mut impl PresentFenceOps<Retired = R>) -> Teardown {
        if self.leaked {
            return Teardown::Leak;
        }
        let queued = self.retired.iter().flat_map(|e| e.fences.as_slice());
        for &fence in self.live.as_slice().iter().chain(queued) {
            if teardown_after(ops.wait(fence)) == Teardown::Leak {
                return Teardown::Leak;
            }
        }
        Teardown::Destroy
    }

    /// Destroys every queued swapchain and every fence.
    ///
    /// # Safety
    /// [`Self::wait_for_all`] returned [`Teardown::Destroy`], and the device is idle.
    pub(super) unsafe fn destroy_all(&mut self, ops: &mut impl PresentFenceOps<Retired = R>) {
        let queued = std::mem::take(&mut self.retired);
        for entry in queued {
            // SAFETY: `wait_for_all` waited for this entry's fences.
            unsafe {
                for &fence in entry.fences.as_slice() {
                    ops.destroy_fence(fence);
                }
                ops.destroy(entry.retired);
            }
        }
        // SAFETY: the device is idle and every present has signalled.
        unsafe {
            for &fence in self.live.as_slice() {
                ops.destroy_fence(fence);
            }
            for &fence in &self.pool.free[..self.pool.len] {
                ops.destroy_fence(fence);
            }
        }
        self.live = FenceList::default();
        self.pool.len = 0;
    }

    /// Waits for the live swapchain's oldest fence and takes it back into the pool. Once a present
    /// had no fence it only polls, so a fence that never signals costs one timeout and not one per
    /// frame.
    fn recycle_oldest(&mut self, ops: &mut impl PresentFenceOps<Retired = R>) {
        let Some(oldest) = self.live.oldest() else {
            return;
        };
        let signalled = if self.live_device_wait {
            ops.is_signalled(oldest)
        } else {
            ops.wait(oldest).is_ok()
        };
        if signalled && ops.reset(oldest).is_ok() {
            self.live.pop_oldest();
            self.give_back(oldest);
        }
    }

    /// Settles each queued entry whose fences have all signalled.
    fn settle_signalled(&mut self, ops: &mut impl PresentFenceOps<Retired = R>) {
        let mut next = 0;
        while next < self.retired.len() {
            let entry = &self.retired[next];
            if !entry.fences.as_slice().iter().all(|&f| ops.is_signalled(f)) {
                next += 1;
                continue;
            }
            let entry = self.retired.remove(next);
            // SAFETY: the entry was queued under `retire`'s contract, and its fences have
            // signalled.
            unsafe { self.settle(entry, ops) };
        }
    }

    /// Waits for what `entry` still needs, then destroys it, or leaks it after a wait that failed.
    ///
    /// # Safety
    /// As [`Self::retire`], for the entry's swapchain.
    unsafe fn settle(&mut self, entry: Retired<R>, ops: &mut impl PresentFenceOps<Retired = R>) {
        // Fences that did not reset, or of a lost device. They cannot go back to the pool.
        let mut spent = FenceList::default();
        let mut outcome = self.wait_for_entry_fences(&entry.fences, &mut spent, ops);
        if outcome == Teardown::Destroy && entry.device_wait {
            outcome = teardown_after(ops.wait_idle());
        }
        match outcome {
            Teardown::Destroy => {
                for &fence in spent.as_slice() {
                    // SAFETY: the fence signalled or the device is lost.
                    unsafe { ops.destroy_fence(fence) };
                }
                // SAFETY: every fence signalled or the device is lost, and the device wait covered
                // a present without a fence. No submission is pending (this function's contract).
                unsafe { ops.destroy(entry.retired) };
            }
            Teardown::Leak => {
                self.leaked = true;
                ops.leak(entry.retired);
                ops.warn(WARN_RETIRED_SWAPCHAIN_LEAK);
            }
        }
    }

    /// Waits for `fences` in order and stops at the first wait that failed. A fence that cannot be
    /// used again goes to `spent`.
    fn wait_for_entry_fences(
        &mut self,
        fences: &FenceList,
        spent: &mut FenceList,
        ops: &mut impl PresentFenceOps<Retired = R>,
    ) -> Teardown {
        for &fence in fences.as_slice() {
            let waited = ops.wait(fence);
            let one = teardown_after(waited);
            if one == Teardown::Leak {
                return Teardown::Leak;
            }
            if waited.is_ok() && ops.reset(fence).is_ok() {
                self.give_back(fence);
            } else if !spent.push(fence) {
                return Teardown::Leak;
            }
        }
        Teardown::Destroy
    }

    #[cfg(test)]
    fn queued(&self) -> usize {
        self.retired.len()
    }

    #[cfg(test)]
    fn free(&self) -> usize {
        self.pool.len
    }

    #[cfg(test)]
    fn live(&self) -> usize {
        self.live.len
    }
}

#[cfg(test)]
mod tests;
