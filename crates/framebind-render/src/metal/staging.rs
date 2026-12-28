//! The shared buffers that uploads pass through. They hold glyph and picture pixels until the
//! slot's next use, which wipes them (`Staging::stage_into`).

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

/// Makes `slot` hold a buffer of at least `bytes` bytes, sized by [`staging_size`].
///
/// # Safety
/// The GPU is done with the slot's current buffer, which is wiped when it is replaced.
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
    *slot = Some(fresh);
    Ok(())
}
