//! The Vulkan calls behind [`PresentFenceOps`].

use ash::vk;

use super::{MAX_PRESENT_FENCES, PresentFenceOps, PresentFences, release_unpresented};
use crate::vulkan::device::Gpu;
use crate::vulkan::swapchain::Swapchain;
use crate::vulkan::{Frame, Teardown, VulkanBackend, WAIT_TIMEOUT_NS, WARN_IMAGE_RELEASE_FAILED};
use crate::warnings::WarningLog;

/// The fields of the backend that the calls need while its [`PresentFences`] is borrowed.
struct GpuFenceOps<'a> {
    gpu: &'a Gpu,
    warnings: &'a mut WarningLog,
    frames: &'a [Frame],
    /// Null unless an image is released.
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
        // SAFETY: the fence belongs to this device, and `PresentFences` destroys it only on this
        // thread.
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
        // SAFETY: the fence has signalled, so nothing is pending on it.
        unsafe { self.gpu.device.reset_fences(&[fence]) }
    }

    fn wait_idle(&mut self) -> Result<(), vk::Result> {
        // SAFETY: the device lives as long as the backend, and only this thread uses its queue.
        unsafe { self.gpu.device.device_wait_idle() }
    }

    unsafe fn destroy(&mut self, mut retired: Swapchain) {
        // SAFETY: this method's contract.
        unsafe { retired.destroy(self.gpu) };
    }

    fn leak(&mut self, retired: Swapchain) {
        // Frees the lists of handles only. The Vulkan objects stay.
        drop(retired);
    }

    unsafe fn destroy_fence(&mut self, fence: vk::Fence) {
        // SAFETY: this method's contract.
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
        // SAFETY: the device has the extension (`Gpu` holds its loader only then). `image` was
        // acquired from this swapchain and never presented.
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
        // SAFETY: an acquire signalled the semaphore, no submission has waited on it, and the
        // slot's fence is not pending (this method's contract). Only this thread uses the queue.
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
    /// Runs `step` on the present fences, or returns `None` when there are none. `swapchain` is
    /// null unless `step` releases an image.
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

    /// The fence for the next present, if one can be had.
    pub(in crate::vulkan) fn take_present_fence(&mut self) -> Option<vk::Fence> {
        self.with_fences(vk::SwapchainKHR::null(), |fences, ops| {
            fences.take_for_present(ops)
        })
        .flatten()
    }

    /// [`PresentFences::presented`].
    pub(in crate::vulkan) fn note_presented_fence(
        &mut self,
        fence: Option<vk::Fence>,
        result: Result<bool, vk::Result>,
    ) {
        if let Some(fences) = self.present_fences.as_mut() {
            fences.presented(fence, result);
        }
    }

    /// Destroys the replaced swapchain `old`, after its present fences when there are any.
    ///
    /// # Safety
    /// No submission that refers to `old` is pending, and every present of it went through
    /// [`VulkanBackend::take_present_fence`] and [`VulkanBackend::note_presented_fence`].
    pub(in crate::vulkan) unsafe fn retire_swapchain(&mut self, mut old: Swapchain) {
        if self.present_fences.is_none() {
            // SAFETY: the device is idle (caller). `Swapchain::destroy` says what is assumed about
            // its presents.
            unsafe { old.destroy(&self.gpu) };
            return;
        }
        // SAFETY: this function's contract.
        self.with_fences(vk::SwapchainKHR::null(), |fences, ops| unsafe {
            fences.retire(old, ops);
        });
    }

    /// Waits for every present fence before the backend's drop destroys anything.
    pub(in crate::vulkan) fn wait_present_fences(&mut self) -> Teardown {
        self.with_fences(vk::SwapchainKHR::null(), |fences, ops| {
            fences.wait_for_all(ops)
        })
        .unwrap_or(Teardown::Destroy)
    }

    /// Destroys the queued swapchains and every present fence.
    ///
    /// # Safety
    /// [`VulkanBackend::wait_present_fences`] returned [`Teardown::Destroy`], and the device is
    /// idle.
    pub(in crate::vulkan) unsafe fn destroy_present_fences(&mut self) {
        // SAFETY: this function's contract.
        self.with_fences(vk::SwapchainKHR::null(), |fences, ops| unsafe {
            fences.destroy_all(ops);
        });
    }

    /// Puts back the image of a frame whose submit failed ([`release_unpresented`]). Does nothing
    /// without present fences.
    ///
    /// # Safety
    /// `image` was acquired from the live swapchain with frame `frame`'s semaphore, and no
    /// submission has waited on that semaphore.
    pub(in crate::vulkan) unsafe fn release_acquired_image(&mut self, frame: usize, image: u32) {
        if !self.gpu.present_fences() {
            return;
        }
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
        // SAFETY: this function's contract.
        if unsafe { release_unpresented(&mut ops, frame, image) }.is_err() {
            ops.warn(WARN_IMAGE_RELEASE_FAILED);
        }
    }
}

/// Makes up to [`MAX_PRESENT_FENCES`] fences, or `None` when not even one could be made.
///
/// # Safety
/// `device` is valid and has `swapchainMaintenance1` enabled.
pub(in crate::vulkan) unsafe fn create_pool(
    device: &ash::Device,
) -> Option<PresentFences<Swapchain>> {
    let mut fences = Vec::with_capacity(MAX_PRESENT_FENCES);
    for _ in 0..MAX_PRESENT_FENCES {
        // SAFETY: valid device (caller).
        match unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) } {
            Ok(fence) => fences.push(fence),
            Err(_) => break,
        }
    }
    (!fences.is_empty()).then(|| PresentFences::new(&fences))
}
