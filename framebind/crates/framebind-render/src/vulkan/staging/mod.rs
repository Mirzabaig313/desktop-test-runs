//! A frame's staging buffer, through which uploads pass.
//!
//! It holds glyph pixels, possibly of a shown password. The range the last upload wrote is wiped at
//! the slot's next use ([`Staging::stage`]) or when the swapchain is replaced
//! ([`wipe_all_once_idle`]), and the whole buffer is wiped when it is destroyed.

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
        // SAFETY: this method's contract.
        unsafe { HostBuffer::wipe_front(self, len) }
    }

    unsafe fn write(&mut self, offset: u64, bytes: &[u8]) {
        // SAFETY: this method's contract.
        unsafe { HostBuffer::write(self, offset, bytes) }
    }
}

impl Staging<HostBuffer> {
    /// [`Staging::stage_into`] for Vulkan. Returns the buffer to copy from, null when there is
    /// none.
    ///
    /// # Safety
    /// The frame's fence was waited on.
    pub unsafe fn stage<'a>(
        &mut self,
        bytes: u64,
        regions: impl Iterator<Item = &'a CopyRegion<'a>>,
        ensure: impl FnOnce(&mut Option<HostBuffer>, u64, bool) -> Result<(), RenderError>,
    ) -> Result<vk::Buffer, RenderError> {
        // SAFETY: this function's contract.
        let staged = unsafe { self.stage_into(bytes, regions, ensure) }?;
        Ok(staged.map_or_else(vk::Buffer::null, |buffer| buffer.buffer))
    }

    /// Wipes and destroys the buffer.
    ///
    /// # Safety
    /// The GPU is done with the buffer.
    pub unsafe fn destroy(&mut self, device: &ash::Device) {
        if let Some(mut buffer) = self.buffer.take() {
            // SAFETY: this function's contract.
            unsafe { buffer.destroy(device) };
        }
        self.used = 0;
    }
}

/// Wipes the last upload's bytes in every slot.
///
/// # Safety
/// The device is idle.
pub(super) unsafe fn wipe_used_in_all<'a>(
    slots: impl Iterator<Item = &'a mut Staging<HostBuffer>>,
) {
    for slot in slots {
        // SAFETY: this function's contract.
        unsafe { slot.wipe_used() };
    }
}

/// Waits until the device is idle, then wipes the last upload's bytes in every slot. When the wait
/// fails, nothing is wiped, since the GPU may still read a slot.
///
/// # Safety
/// `wait_idle` returns `Ok` only once the device is idle.
pub(super) unsafe fn wipe_all_once_idle<'a, E>(
    wait_idle: impl FnOnce() -> Result<(), E>,
    slots: impl Iterator<Item = &'a mut Staging<HostBuffer>>,
) -> Result<(), E> {
    wait_idle()?;
    // SAFETY: the device is idle.
    unsafe { wipe_used_in_all(slots) };
    Ok(())
}

#[cfg(test)]
mod tests;
