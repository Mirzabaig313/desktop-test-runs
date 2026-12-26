//! The Vulkan calls behind [`PresentFenceOps`]: they run only on a device, and the decisions
//! that call them are tested with a fake (`retire/tests.rs`).

use ash::vk;

use super::{MAX_PRESENT_FENCES, PresentFenceOps, PresentFences, release_unpresented};
use crate::vulkan::device::Gpu;
use crate::vulkan::swapchain::Swapchain;
use crate::vulkan::{Frame, Teardown, VulkanBackend, WAIT_TIMEOUT_NS, WARN_IMAGE_RELEASE_FAILED};
use crate::warnings::WarningLog;

/// The device's present fences and frame slots, borrowed from the backend field by field while
/// its [`PresentFences`] is borrowed too.
struct GpuFenceOps<'a> {
    gpu: &'a Gpu,
    warnings: &'a mut WarningLog,
    frames: &'a [Frame],
    /// The live swapchain, for the release of an unpresented image; null while no release runs.
    swapchain: vk::SwapchainKHR,
}

impl GpuFenceOps<'_> {
    fn slot(&self, frame: usize) -> Result<&Frame, vk::Result> {
        self.frames.get(frame).ok_or(vk::Result::ERROR_UNKNOWN)
    }
}

impl PresentFenceOps for GpuFenceOps<'_> {
    type Retired = Swapchain;

    fn is_signalled(&mut self, fence: vk::Fence) -> bool {
        // SAFETY: the fence belongs to this device and is not destroyed during the call: it is
        // the pool's, the live swapchain's or a queued entry's, and `PresentFences` destroys a
        // fence only in `settle` and `destroy_all`, which run on this thread, not in this call.
        let status = unsafe { self.gpu.device.get_fence_status(fence) };
        status == Ok(true)
    }

    fn wait(&mut self, fence: vk::Fence) -> Result<(), vk::Result> {
        // SAFETY: as for `is_signalled`.
        unsafe {
            self.gpu
                .device
                .wait_for_fences(&[fence], true, WAIT_TIMEOUT_NS)
        }
    }

    fn reset(&mut self, fence: vk::Fence) -> Result<(), vk::Result> {
        // SAFETY: the fence signalled (`PresentFences` resets only after a wait or a status read
        // that found it signalled), so no queue operation is pending on it.
        unsafe { self.gpu.device.reset_fences(&[fence]) }
    }

    fn wait_idle(&mut self) -> Result<(), vk::Result> {
        // SAFETY: the device lives as long as the backend, and `&mut` access to the backend makes
        // this thread the only one using its queue, as `vkDeviceWaitIdle` requires.
        unsafe { self.gpu.device.device_wait_idle() }
    }

    unsafe fn destroy(&mut self, mut retired: Swapchain) {
        // SAFETY: the trait's duty, which `Swapchain::destroy` states, is the caller's.
        unsafe { retired.destroy(self.gpu) };
    }

    fn leak(&mut self, retired: Swapchain) {
        // Only the swapchain's own host memory (its lists of handles) is freed here; every Vulkan
        // object it names stays, because the presentation engine may still use it.
        drop(retired);
    }

    unsafe fn destroy_fence(&mut self, fence: vk::Fence) {
        // SAFETY: the trait's duty: no present or submission uses the fence.
        unsafe { self.gpu.device.destroy_fence(fence, None) };
    }

    fn warn(&mut self, kind: &'static str) {
        self.warnings.note(kind);
    }

    fn has_swapchain(&self) -> bool {
        self.swapchain != vk::SwapchainKHR::null()
    }

    fn release_image(&mut self, image: u32) -> Result<(), vk::Result> {
        let Some(maintenance) = &self.gpu.swapchain_maintenance else {
            return Err(vk::Result::ERROR_EXTENSION_NOT_PRESENT);
        };
        let indices = [image];
        let info = vk::ReleaseSwapchainImagesInfoEXT::default()
            .swapchain(self.swapchain)
            .image_indices(&indices);
        // SAFETY: the extension and its feature are enabled on this device (`Gpu` holds the
        // loader only then); the swapchain is the live one and `image` was acquired from it and
        // never presented (`release_unpresented`'s contract).
        unsafe { maintenance.release_swapchain_images(&info) }
    }

    unsafe fn signal_slot_after_acquire(&mut self, frame: usize) -> Result<(), vk::Result> {
        let slot = self.slot(frame)?;
        let d = &self.gpu.device;
        let wait = [slot.image_available];
        let stages = [vk::PipelineStageFlags::ALL_COMMANDS];
        let batch = vk::SubmitInfo::default()
            .wait_semaphores(&wait)
            .wait_dst_stage_mask(&stages);
        // SAFETY: the semaphore was signalled by an acquire that no submission has waited on, and
        // the slot's fence is not pending (the trait's duty), so it may be reset and signalled by
        // this batch. The queue is used only by this thread.
        unsafe {
            d.reset_fences(&[slot.in_flight])?;
            d.queue_submit(self.gpu.queue, &[batch], slot.in_flight)
        }
    }

    fn wait_slot(&mut self, frame: usize) -> Result<(), vk::Result> {
        let slot = self.slot(frame)?;
        // SAFETY: the slot's fence belongs to this device and lives as long as the backend.
        unsafe {
            self.gpu
                .device
                .wait_for_fences(&[slot.in_flight], true, WAIT_TIMEOUT_NS)
        }
    }
}

impl VulkanBackend {
    /// Runs `step` on the present fences with the device calls borrowed from this backend's
    /// fields; `None` without present fences. `swapchain` is the handle a release names, or null
    /// when none is needed.
    fn with_fences<T>(
        &mut self,
        swapchain: vk::SwapchainKHR,
        step: impl FnOnce(&mut PresentFences<Swapchain>, &mut GpuFenceOps<'_>) -> T,
    ) -> Option<T> {
        let fences = self.present_fences.as_mut()?;
        let mut ops = GpuFenceOps {
            gpu: &self.gpu,
            warnings: &mut self.warnings,
            frames: &self.frames,
            swapchain,
        };
        Some(step(fences, &mut ops))
    }

    /// The fence the next present carries; `None` without present fences, and when none can be
    /// had ([`PresentFences::take_for_present`]).
    pub(in crate::vulkan) fn take_present_fence(&mut self) -> Option<vk::Fence> {
        self.with_fences(vk::SwapchainKHR::null(), |fences, ops| {
            fences.take_for_present(ops)
        })
        .flatten()
    }

    /// Records the fence a present carried, by what the present returned
    /// ([`PresentFences::presented`]).
    pub(in crate::vulkan) fn note_presented_fence(
        &mut self,
        fence: Option<vk::Fence>,
        result: Result<bool, vk::Result>,
    ) {
        if let Some(fences) = self.present_fences.as_mut() {
            fences.presented(fence, result);
        }
    }

    /// Destroys the swapchain `old` that a new one replaced: at once without present fences, as
    /// before they existed, otherwise after the fences of its own presents signalled
    /// ([`PresentFences::retire`]).
    ///
    /// # Safety
    /// No submission that refers to `old`'s images, views, framebuffers or semaphores is pending
    /// (the device was waited idle), and every present of `old` went through
    /// [`VulkanBackend::take_present_fence`] and [`VulkanBackend::note_presented_fence`].
    pub(in crate::vulkan) unsafe fn retire_swapchain(&mut self, mut old: Swapchain) {
        if self.present_fences.is_none() {
            // SAFETY: the device wait (caller), and the assumption `Swapchain::destroy` states
            // for a present that passed no fence.
            unsafe { old.destroy(&self.gpu) };
            return;
        }
        // SAFETY: this function's contract is `retire`'s duty.
        self.with_fences(vk::SwapchainKHR::null(), |fences, ops| unsafe {
            fences.retire(old, ops);
        });
    }

    /// Waits for every present fence of the live swapchain and the queue before the backend's
    /// drop destroys anything: [`Teardown::Leak`] when one did not signal in time or a swapchain
    /// was leaked earlier. [`Teardown::Destroy`] without present fences.
    pub(in crate::vulkan) fn wait_present_fences(&mut self) -> Teardown {
        self.with_fences(vk::SwapchainKHR::null(), |fences, ops| {
            fences.wait_for_all(ops)
        })
        .unwrap_or(Teardown::Destroy)
    }

    /// Destroys the queued swapchains and every present fence.
    ///
    /// # Safety
    /// [`VulkanBackend::wait_present_fences`] returned [`Teardown::Destroy`] and the device is
    /// idle.
    pub(in crate::vulkan) unsafe fn destroy_present_fences(&mut self) {
        // SAFETY: this function's contract is `destroy_all`'s duty.
        self.with_fences(vk::SwapchainKHR::null(), |fences, ops| unsafe {
            fences.destroy_all(ops);
        });
    }

    /// Consumes the semaphore that frame `frame`'s acquire of `image` signalled, then puts the
    /// image back ([`release_unpresented`]), for a frame whose submit failed. Nothing without
    /// present fences. Without a live swapchain, or when a step fails, it counts one
    /// `AcquiredImageReleaseFailed`.
    ///
    /// # Safety
    /// `image` was acquired from the live swapchain with frame `frame`'s semaphore, and no
    /// submission has waited on that semaphore.
    pub(in crate::vulkan) unsafe fn release_acquired_image(&mut self, frame: usize, image: u32) {
        if !self.gpu.present_fences() {
            return;
        }
        // Without a live swapchain (null here) the semaphore is still consumed and the release
        // is skipped, which counts the warning (`release_unpresented`).
        let swapchain = self
            .swapchain
            .as_ref()
            .map_or(vk::SwapchainKHR::null(), |sc| sc.handle);
        let mut ops = GpuFenceOps {
            gpu: &self.gpu,
            warnings: &mut self.warnings,
            frames: &self.frames,
            swapchain,
        };
        // SAFETY: this function's contract is `release_unpresented`'s duty.
        if unsafe { release_unpresented(&mut ops, frame, image) }.is_err() {
            ops.warn(WARN_IMAGE_RELEASE_FAILED);
        }
    }
}

/// Makes the pool of [`MAX_PRESENT_FENCES`] unsignalled fences. A pool with fewer, when a
/// creation failed, is used as it is (a present that finds the pool empty goes without a fence);
/// `None` when not one fence could be made.
///
/// # Safety
/// `device` is valid, and it was made with `swapchainMaintenance1` enabled.
pub(in crate::vulkan) unsafe fn create_pool(
    device: &ash::Device,
) -> Option<PresentFences<Swapchain>> {
    let mut fences = Vec::with_capacity(MAX_PRESENT_FENCES);
    for _ in 0..MAX_PRESENT_FENCES {
        // SAFETY: plain object creation on a valid device (caller).
        match unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) } {
            Ok(fence) => fences.push(fence),
            Err(_) => break,
        }
    }
    (!fences.is_empty()).then(|| PresentFences::new(&fences))
}
