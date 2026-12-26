//! The shared buffers uploads pass through: a frame slot's staging buffer holds glyph and picture
//! pixels until the slot's next use, which wipes the range the last upload wrote
//! (`Staging::stage_into`, the code Vulkan's staging runs too).

use super::device::{Device, SharedBuffer};
use crate::backend::RenderError;
use crate::staging::{StagingBuffer, staging_size};

impl StagingBuffer for SharedBuffer {
    fn size(&self) -> u64 {
        SharedBuffer::size(self)
    }

    unsafe fn wipe_front(&mut self, len: u64) {
        // SAFETY: the caller's duty is `SharedBuffer::wipe_front`'s.
        unsafe { SharedBuffer::wipe_front(self, len) }
    }

    unsafe fn write(&mut self, offset: u64, bytes: &[u8]) {
        // SAFETY: the caller's duty is `SharedBuffer::write`'s.
        unsafe { SharedBuffer::write(self, offset, bytes) }
    }
}

/// Makes `slot` hold a shared buffer of at least `bytes` bytes, by the size rule of
/// [`staging_size`]. A replaced buffer is dropped, which wipes all of it.
///
/// # Safety
/// The GPU is done with the slot's current buffer: dropping it wipes every byte.
pub(crate) unsafe fn ensure_shared(
    device: &Device,
    slot: &mut Option<SharedBuffer>,
    bytes: u64,
    shrink: bool,
) -> Result<(), RenderError> {
    let current = slot.as_ref().map(SharedBuffer::size);
    let Some(size) = staging_size(bytes, current, shrink) else {
        return Ok(());
    };
    let fresh = SharedBuffer::new(device, size)?;
    // The old buffer is dropped here, wiped: the caller's duty says the GPU is done with it.
    *slot = Some(fresh);
    Ok(())
}
