//! A frame's staging slot: the host-visible buffer atlas uploads pass through, and how many of
//! its bytes the last upload wrote.
//!
//! Staging holds glyph pixels (a shown password among them). They stay after the copy until
//! the slot's next use, which wipes the range the last upload wrote, after the fence wait and
//! before writing anything new ([`Staging::stage`]), or until a swapchain teardown wipes every
//! slot's range once the device is idle ([`wipe_all_once_idle`]). Only that range is
//! wiped, never the whole buffer, which grows for a large upload (about 1 MiB for a full
//! atlas upload): a frame that follows no upload wipes nothing, and none of this allocates or
//! asks for a frame. Destroying the buffer wipes all of it ([`HostBuffer::destroy`]); a grown
//! buffer is destroyed and replaced by a small one once uploads are small again
//! ([`STAGING_SHRINK_AFTER_FRAMES`](crate::staging::STAGING_SHRINK_AFTER_FRAMES)).
//!
//! The tests run this order over plain memory with a fake idle wait; the three call sites that
//! pass the real device run only on a device: `record` (`Staging::stage`), `recreate_swapchain`
//! (`wipe_all_once_idle`) and the backend's `Drop` (`Staging::destroy`, which wipes the whole
//! buffer after an idle wait that returned `Ok` or `ERROR_DEVICE_LOST`; after any other result
//! the buffer is leaked, still mapped and not wiped).

use ash::vk;

use super::device::HostBuffer;
use crate::backend::RenderError;
use crate::staging::{Staging, StagingBuffer};
use crate::upload_plan::CopyRegion;

impl StagingBuffer for HostBuffer {
    fn size(&self) -> u64 {
        self.size
    }

    unsafe fn wipe_front(&mut self, len: u64) {
        // SAFETY: the caller's duty is `HostBuffer::wipe_front`'s.
        unsafe { HostBuffer::wipe_front(self, len) }
    }

    unsafe fn write(&mut self, offset: u64, bytes: &[u8]) {
        // SAFETY: the caller's duty is `HostBuffer::write`'s.
        unsafe { HostBuffer::write(self, offset, bytes) }
    }
}

impl Staging<HostBuffer> {
    /// [`Staging::stage_into`] for Vulkan: returns the buffer to copy from (null when there is
    /// none).
    ///
    /// # Safety
    /// The frame's fence was waited on, so the GPU is done with this slot's buffer.
    pub unsafe fn stage<'a>(
        &mut self,
        bytes: u64,
        regions: impl Iterator<Item = &'a CopyRegion<'a>>,
        ensure: impl FnOnce(&mut Option<HostBuffer>, u64, bool) -> Result<(), RenderError>,
    ) -> Result<vk::Buffer, RenderError> {
        // SAFETY: the caller waited on the frame's fence (this function's contract).
        let staged = unsafe { self.stage_into(bytes, regions, ensure) }?;
        Ok(staged.map_or_else(vk::Buffer::null, |buffer| buffer.buffer))
    }

    /// Destroys the buffer, which wipes all of it first ([`HostBuffer::destroy`]).
    ///
    /// # Safety
    /// The GPU is done with the buffer.
    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        if let Some(mut buffer) = self.buffer.take() {
            // SAFETY: the caller guarantees the GPU is done with the buffer: the backend's drop
            // calls this only after an idle wait that returned `Ok` or `ERROR_DEVICE_LOST`.
            unsafe { buffer.destroy(device) };
        }
        self.used = 0;
    }
}

/// Wipes the last upload's bytes in every slot ([`Staging::wipe_used`]): for when the
/// swapchain is torn down, so no glyph pixels wait in staging for a slot's next frame.
///
/// # Safety
/// The device is idle, so the GPU is done with every slot.
pub(super) unsafe fn wipe_used_in_all<'a>(
    slots: impl Iterator<Item = &'a mut Staging<HostBuffer>>,
) {
    for slot in slots {
        // SAFETY: the caller guarantees the device is idle, so the GPU is done with every
        // slot.
        unsafe { slot.wipe_used() };
    }
}

/// Waits for the device to go idle with `wait_idle`, then wipes the last upload's bytes in
/// every slot ([`wipe_used_in_all`]). When the wait fails, the GPU may still read a slot, so
/// nothing is wiped, every count is kept, and the wait's error is returned.
///
/// # Safety
/// `wait_idle` returns `Ok` only once the device is idle.
pub(super) unsafe fn wipe_all_once_idle<'a, E>(
    wait_idle: impl FnOnce() -> Result<(), E>,
    slots: impl Iterator<Item = &'a mut Staging<HostBuffer>>,
) -> Result<(), E> {
    wait_idle()?;
    // SAFETY: `wait_idle` returned `Ok`, so the device is idle (the caller's duty).
    unsafe { wipe_used_in_all(slots) };
    Ok(())
}

#[cfg(test)]
mod tests;
