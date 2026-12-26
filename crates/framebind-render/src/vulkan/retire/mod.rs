//! Present fences, where the device has them (`VK_EXT_swapchain_maintenance1`), and the retired
//! swapchains they free.
//!
//! Without the extension a present passes no fence, so nothing proves the presentation engine
//! is done with a swapchain's images and its `render_finished` semaphores when `vkDeviceWaitIdle`
//! returns, and the backend destroys them on that assumption (`Swapchain::destroy`). With it,
//! each present carries a fence of its own from a fixed pool, and a swapchain that is replaced
//! is destroyed only after the fences of its own presents have signalled:
//!
//! - The pool holds [`MAX_PRESENT_FENCES`] fences, made once. A swapchain holds at most
//!   [`MAX_FENCES_PER_SWAPCHAIN`] unsignalled fences: when it holds that many, the next present
//!   first waits (at most `WAIT_TIMEOUT_NS`) for the oldest, resets it and takes it back. A
//!   fence goes back to the pool only after it signalled and was reset.
//! - A swapchain that is replaced takes the fences of its own presents with it into a queue of
//!   at most [`MAX_RETIRED_SWAPCHAINS`] entries, and the new swapchain takes fences from the
//!   pool, so an entry never waits for a fence a newer present reuses. Each present polls the
//!   queue and settles the entries whose fences all signalled. A replace while the queue is full
//!   waits for the oldest entry's fences first.
//! - An entry whose fence does not signal within `WAIT_TIMEOUT_NS` is leaked, not destroyed, with
//!   `warning=RetiredSwapchainLeak`: the presentation engine may still use it, and the backend's
//!   drop leaks the device with it ([`PresentFences::wait_for_all`]).
//! - When no fence can be had (the pool is empty, or the oldest fence did not signal), the
//!   present goes without one, one `warning=PresentFencesEmpty` is counted for that swapchain,
//!   and the swapchain is replaced on the device wait: `vkDeviceWaitIdle` first, as without the
//!   extension, and the same assumption.
//!
//! An image acquired and never presented (a frame whose submit failed) first has its acquire's
//! semaphore consumed: an empty batch waits on the frame's `image_available` semaphore and
//! signals the frame's `in_flight` fence, which is waited on. Only then does the image go back
//! through `vkReleaseSwapchainImagesEXT` ([`release_unpresented`]): the specification does not
//! say whether the acquire's pending signal survives a release.
//!
//! The decisions are pure, over [`PresentFenceOps`], and tested with a fake. The Vulkan calls
//! (`gpu.rs`) run only on a device.

use ash::vk;

use super::{
    FRAMES_IN_FLIGHT, Teardown, WARN_PRESENT_FENCES_EMPTY, WARN_RETIRED_SWAPCHAIN_LEAK,
    teardown_after,
};

mod gpu;

pub(super) use self::gpu::create_pool;

/// The most swapchains the backend keeps after replacing them, each until the fences of its own
/// presents have signalled. When the queue is full and another swapchain is replaced, the
/// oldest entry is settled first: its fences are waited for, at most `WAIT_TIMEOUT_NS` each, and
/// it is destroyed, or leaked after a timeout.
pub(super) const MAX_RETIRED_SWAPCHAINS: usize = 4;

/// The present fences the backend makes, written as the number:
/// `(MAX_RETIRED_SWAPCHAINS + 1) * MAX_FENCES_PER_SWAPCHAIN`, the live swapchain's and each
/// queued entry's. With the pool empty a present goes without a fence ([`PresentFences`]).
pub(super) const MAX_PRESENT_FENCES: usize = 10;

/// The unsignalled fences one swapchain holds: one for each frame in flight.
const MAX_FENCES_PER_SWAPCHAIN: usize = FRAMES_IN_FLIGHT as usize;

const _: () = assert!(
    MAX_PRESENT_FENCES == (MAX_RETIRED_SWAPCHAINS + 1) * MAX_FENCES_PER_SWAPCHAIN,
    "the pool covers the live swapchain and every queued entry"
);

/// The device side of present fences, called by [`PresentFences`] and [`release_unpresented`].
pub(super) trait PresentFenceOps {
    /// A replaced swapchain, with what must go with it.
    type Retired;

    /// Whether `fence` has signalled, without waiting; a failed query reads as not signalled.
    fn is_signalled(&mut self, fence: vk::Fence) -> bool;
    /// Waits for `fence`, at most `WAIT_TIMEOUT_NS`.
    fn wait(&mut self, fence: vk::Fence) -> Result<(), vk::Result>;
    /// Resets `fence`, which has signalled.
    fn reset(&mut self, fence: vk::Fence) -> Result<(), vk::Result>;
    /// Waits until the device is idle.
    fn wait_idle(&mut self) -> Result<(), vk::Result>;
    /// Destroys `retired`.
    ///
    /// # Safety
    /// The presentation engine and the device are done with `retired`: the fences of every
    /// present of its swapchain signalled, or the device wait covered them (the assumption the
    /// swapchain's own `destroy` states), and no submission that refers to it is pending.
    unsafe fn destroy(&mut self, retired: Self::Retired);
    /// Gives `retired` up without destroying it: the presentation engine may still use it.
    fn leak(&mut self, retired: Self::Retired);
    /// Destroys `fence`.
    ///
    /// # Safety
    /// No present or submission uses `fence`.
    unsafe fn destroy_fence(&mut self, fence: vk::Fence);
    /// Counts one occurrence of the warning `kind`.
    fn warn(&mut self, kind: &'static str);
    /// Whether there is a live swapchain to give an image back to.
    fn has_swapchain(&self) -> bool;
    /// Gives the acquired, unpresented `image` back to its swapchain
    /// (`vkReleaseSwapchainImagesEXT`); called only when there is one.
    fn release_image(&mut self, image: u32) -> Result<(), vk::Result>;
    /// Resets frame `frame`'s `in_flight` fence and submits an empty batch that waits on the
    /// frame's `image_available` semaphore and signals that fence.
    ///
    /// # Safety
    /// The frame's semaphore was signalled by an acquire and no submission has waited on it, and
    /// the frame's fence is not pending.
    unsafe fn signal_slot_after_acquire(&mut self, frame: usize) -> Result<(), vk::Result>;
    /// Waits for frame `frame`'s `in_flight` fence, at most `WAIT_TIMEOUT_NS`.
    fn wait_slot(&mut self, frame: usize) -> Result<(), vk::Result>;
}

/// Consumes the acquire's semaphore of an image that was never presented, then puts the image
/// back. The empty batch that waits on the semaphore is submitted and waited for first: the
/// specification does not say that the acquire's pending signal survives a release, and a
/// driver that dropped it would leave the batch waiting for ever. The three steps run
/// whatever an earlier one returns (the wait only after a batch was submitted); the first error
/// is returned.
///
/// # Safety
/// `image` was acquired with frame `frame`'s semaphore and never presented, and no submission
/// has waited on that semaphore (the frame's submit failed).
pub(super) unsafe fn release_unpresented(
    ops: &mut impl PresentFenceOps,
    frame: usize,
    image: u32,
) -> Result<(), vk::Result> {
    // SAFETY: the semaphore was signalled by the acquire and unwaited, and the frame's fence is
    // not pending, as this function's contract says (the failed submit enqueued nothing).
    let consumed = unsafe { ops.signal_slot_after_acquire(frame) };
    // Without the batch there is nothing to wait for.
    let waited = if consumed.is_ok() {
        ops.wait_slot(frame)
    } else {
        Ok(())
    };
    // Without a swapchain there is nothing to put the image back to; the semaphore was
    // consumed all the same.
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

    /// Adds `fence` as the newest; `false` when the list is full and the fence was not kept.
    /// The callers keep the list below its bound, so `false` is a bug the caller must not
    /// ignore: it marks the swapchain for the device wait.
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

/// The fences no present holds: signalled, reset, ready for the next present.
struct FencePool {
    free: [vk::Fence; MAX_PRESENT_FENCES],
    len: usize,
}

impl FencePool {
    fn take(&mut self) -> Option<vk::Fence> {
        self.len = self.len.checked_sub(1)?;
        Some(self.free[self.len])
    }

    /// Takes `fence` back; `false` when the pool is full and the fence was not kept. The pool
    /// holds every fence the backend made, so `false` means a fence came back twice or from
    /// elsewhere: a bug the caller must not ignore.
    fn give(&mut self, fence: vk::Fence) -> bool {
        let Some(slot) = self.free.get_mut(self.len) else {
            return false;
        };
        *slot = fence;
        self.len += 1;
        true
    }
}

/// Whether a present that returned `result` left its fence unused and unsignalled, so the fence
/// can go back to the pool at once. The specification says that when a call fails to enqueue its
/// work (`ERROR_OUT_OF_HOST_MEMORY`, `ERROR_OUT_OF_DEVICE_MEMORY`), the state of every resource
/// and synchronization primitive it names is unaffected by the call or its failure: the fence was
/// never submitted and never signals. For `ERROR_OUT_OF_DATE_KHR`,
/// `ERROR_SURFACE_LOST_KHR` and `ERROR_FULL_SCREEN_EXCLUSIVE_MODE_LOST_EXT` the request is
/// still considered enqueued (its wait semaphores execute), and the specification does not say
/// whether its fence signals; `ERROR_DEVICE_LOST` is returned when the implementation cannot
/// promise that the state is intact. Those results, `SUCCESS` and `SUBOPTIMAL_KHR` keep the
/// fence, and its swapchain's retirement waits for it with a timeout.
fn present_left_fence_unused(result: Result<bool, vk::Result>) -> bool {
    matches!(
        result,
        Err(vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY)
    )
}

/// A replaced swapchain waiting for the fences of its own presents.
struct Retired<R> {
    retired: R,
    fences: FenceList,
    /// A present of this swapchain went without a fence: its replace waits for the device too.
    device_wait: bool,
}

/// The present fences of a backend: the pool, the live swapchain's fences and the queue of
/// replaced swapchains. `R` is what a replaced swapchain leaves to destroy.
pub(super) struct PresentFences<R> {
    pool: FencePool,
    live: FenceList,
    /// A present of the live swapchain went without a fence ([`Self::take_for_present`]).
    live_device_wait: bool,
    retired: Vec<Retired<R>>,
    /// An entry was leaked, or a fence is no longer tracked: the backend's drop must leak the
    /// device too.
    leaked: bool,
}

impl<R> PresentFences<R> {
    /// The pool of `fences`, unsignalled; fences past [`MAX_PRESENT_FENCES`] are not kept.
    pub(super) fn new(fences: &[vk::Fence]) -> Self {
        let mut pool = FencePool {
            free: [vk::Fence::null(); MAX_PRESENT_FENCES],
            len: 0,
        };
        for &fence in fences.iter().take(MAX_PRESENT_FENCES) {
            // At most `MAX_PRESENT_FENCES` are offered, so the pool has room for each.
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

    /// The fence for the next present of the live swapchain, or `None` when no fence can be
    /// had: the swapchain holds [`MAX_FENCES_PER_SWAPCHAIN`] fences and the oldest did not
    /// signal in time, or the pool is empty. A present without a fence marks the swapchain for
    /// the device wait and counts one `PresentFencesEmpty` for it. Polls the queue first and
    /// settles the entries whose fences signalled. Allocates nothing, apart from the first count
    /// of a warning.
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

    /// Records the fence a present carried, by what the present returned. A fence the present
    /// left unused ([`present_left_fence_unused`]: the call failed to enqueue) goes back to the
    /// pool. Any other fence stays with the live swapchain, an out-of-date present's included:
    /// whether it signals is not confirmed, so the retired entry waits for it with a timeout and
    /// leaks on one.
    pub(super) fn presented(&mut self, fence: Option<vk::Fence>, result: Result<bool, vk::Result>) {
        let Some(fence) = fence else {
            return;
        };
        if present_left_fence_unused(result) {
            self.give_back(fence);
        } else if !self.live.push(fence) {
            // The fence is not tracked and may be pending: the swapchain is replaced on the
            // device wait, and the device is never destroyed under it.
            self.live_device_wait = true;
            self.leaked = true;
        }
    }

    /// Returns a signalled, reset (or never used) fence to the pool. A pool that is full cannot
    /// keep it: the fence is not tracked any more, so the device is never destroyed under it.
    fn give_back(&mut self, fence: vk::Fence) {
        if !self.pool.give(fence) {
            self.leaked = true;
        }
    }

    /// Replaces the live swapchain `retired`: it takes the live fences with it. With no fence and
    /// no present without one, nothing is outstanding and it is destroyed at once. With a present
    /// that had no fence it is settled now on the device wait. Otherwise it joins the queue,
    /// after the oldest entry is settled when the queue is full.
    ///
    /// # Safety
    /// No submission that refers to `retired`'s images, views, framebuffers or semaphores is
    /// pending (the caller waited for the device to go idle), and every present of its swapchain
    /// went through [`Self::take_for_present`] and [`Self::presented`].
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
            // SAFETY: the caller's duty above; with no fence and no fenceless present nothing
            // else is outstanding, and with one `settle` waits for the fences it has and for the
            // device.
            unsafe { self.settle(entry, ops) };
            return;
        }
        if self.retired.len() == MAX_RETIRED_SWAPCHAINS {
            let oldest = self.retired.remove(0);
            // SAFETY: the oldest entry was queued under this function's duty; `settle` waits for
            // its fences before it destroys.
            unsafe { self.settle(oldest, ops) };
        }
        self.retired.push(entry);
    }

    /// Waits for every fence of the live swapchain and the queue, each at most
    /// `WAIT_TIMEOUT_NS`. [`Teardown::Leak`] when one did not signal or an entry was leaked
    /// before: the device must not be destroyed then. It stops at the first fence that did not
    /// signal, and waits for nothing after a leak. At most one wait ends in a timeout, but each
    /// wait that succeeds can take up to `WAIT_TIMEOUT_NS`, and the drop (on the UI thread,
    /// through `RenderThread::stop`) waits for up to [`MAX_PRESENT_FENCES`] fences. Destroys
    /// nothing.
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

    /// Destroys every queued swapchain and every fence, the pool's and the ones in use.
    ///
    /// # Safety
    /// [`Self::wait_for_all`] returned [`Teardown::Destroy`] and the device is idle.
    pub(super) unsafe fn destroy_all(&mut self, ops: &mut impl PresentFenceOps<Retired = R>) {
        let queued = std::mem::take(&mut self.retired);
        for entry in queued {
            // SAFETY: `wait_for_all` waited for this entry's fences (this function's contract).
            unsafe {
                for &fence in entry.fences.as_slice() {
                    ops.destroy_fence(fence);
                }
                ops.destroy(entry.retired);
            }
        }
        // SAFETY: the device is idle and every present signalled (this function's contract), so
        // no present or submission uses a live or pooled fence.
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

    /// Waits for the live swapchain's oldest fence, resets it and takes it back into the pool.
    /// A fence that did not signal in time, or did not reset, stays with its swapchain. A
    /// swapchain that already went without a fence has used its one wait: its oldest fence is
    /// only polled from then on, so a fence that never signals ends one wait in a timeout, not
    /// one for each frame.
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

    /// Settles each queued entry whose fences all signalled, without waiting.
    fn settle_signalled(&mut self, ops: &mut impl PresentFenceOps<Retired = R>) {
        let mut next = 0;
        while next < self.retired.len() {
            let entry = &self.retired[next];
            if !entry.fences.as_slice().iter().all(|&f| ops.is_signalled(f)) {
                next += 1;
                continue;
            }
            let entry = self.retired.remove(next);
            // SAFETY: `retire` queued the entry under its duty (no submission that refers to the
            // swapchain is pending), and each of its fences was just read as signalled, so the
            // presentation engine is done with the swapchain's presents.
            unsafe { self.settle(entry, ops) };
        }
    }

    /// Waits for `entry`'s fences (and the device, for a swapchain with a present that had none),
    /// returns the fences that signalled to the pool, then destroys the swapchain, or leaks it
    /// when a wait did not end `Ok` or with a lost device ([`teardown_after`]). After the first
    /// wait that leaks it waits for nothing more, so at most one wait of an entry ends in a
    /// timeout (each wait that succeeds can take up to `WAIT_TIMEOUT_NS`, and an entry on the
    /// device wait adds a `vkDeviceWaitIdle`, which has no timeout).
    ///
    /// # Safety
    /// As [`Self::retire`]'s duty for the entry's swapchain.
    unsafe fn settle(&mut self, entry: Retired<R>, ops: &mut impl PresentFenceOps<Retired = R>) {
        // Fences no present uses any more that cannot go back to the pool: one that did not
        // reset, and one of a lost device.
        let mut spent = FenceList::default();
        let mut outcome = self.wait_for_entry_fences(&entry.fences, &mut spent, ops);
        if outcome == Teardown::Destroy && entry.device_wait {
            outcome = teardown_after(ops.wait_idle());
        }
        match outcome {
            Teardown::Destroy => {
                for &fence in spent.as_slice() {
                    // SAFETY: the fence signalled, or the device is lost, so no present uses it.
                    unsafe { ops.destroy_fence(fence) };
                }
                // SAFETY: every fence of the swapchain's presents signalled, or the device is
                // lost, and the device wait covered a present that had no fence (the assumption
                // `Swapchain::destroy` states); no submission is pending (this function's
                // contract).
                unsafe { ops.destroy(entry.retired) };
            }
            Teardown::Leak => {
                self.leaked = true;
                ops.leak(entry.retired);
                ops.warn(WARN_RETIRED_SWAPCHAIN_LEAK);
            }
        }
    }

    /// Waits for each of `fences`, in order, and stops at the first wait that leaks. A fence that
    /// signalled and reset goes back to the pool; one that did not reset, or of a lost device,
    /// goes to `spent`. [`Teardown::Leak`] when a wait ended otherwise (or `spent` could not
    /// keep a fence).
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

    /// How many swapchains wait in the queue.
    #[cfg(test)]
    fn queued(&self) -> usize {
        self.retired.len()
    }

    /// How many fences the pool holds.
    #[cfg(test)]
    fn free(&self) -> usize {
        self.pool.len
    }

    /// How many fences the live swapchain holds.
    #[cfg(test)]
    fn live(&self) -> usize {
        self.live.len
    }
}

#[cfg(test)]
mod tests;
