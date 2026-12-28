//! One frame's staging buffer: how much of it is in use, when it is wiped, and when it shrinks. The
//! buffer itself is Vulkan's or Metal's.

use crate::backend::RenderError;
use crate::upload_plan::CopyRegion;

#[cfg(test)]
mod tests;

/// The smallest staging buffer. A larger one shrinks back to it after a while.
pub(crate) const KEEP_STAGING_BYTES: u64 = 64 << 10;

/// Frames without an upload larger than [`KEEP_STAGING_BYTES`] before a larger buffer shrinks.
/// About two seconds at 60 Hz.
pub(crate) const STAGING_SHRINK_AFTER_FRAMES: u32 = 120;

/// The size of the new buffer needed for `bytes`, or `None` when the current one will do. With
/// `shrink`, a buffer larger than needed is replaced as well.
pub(crate) fn staging_size(bytes: u64, current: Option<u64>, shrink: bool) -> Option<u64> {
    let size = bytes.max(KEEP_STAGING_BYTES).next_power_of_two();
    let fits = |held: u64| held >= bytes && !(shrink && held > size);
    if current.is_some_and(fits) {
        None
    } else {
        Some(size)
    }
}

/// A buffer that uploads are written into.
pub(crate) trait StagingBuffer {
    fn size(&self) -> u64;

    /// Zeroes the first `len` bytes, or all when `len` is larger.
    ///
    /// # Safety
    ///
    /// No unfinished GPU command reads or writes those bytes.
    unsafe fn wipe_front(&mut self, len: u64);

    /// Copies `bytes` to `offset`. The range must lie inside the buffer.
    ///
    /// # Safety
    ///
    /// No unfinished GPU command reads those bytes.
    unsafe fn write(&mut self, offset: u64, bytes: &[u8]);
}

pub(crate) struct Staging<B> {
    /// `None` until the first upload.
    pub(crate) buffer: Option<B>,
    /// Bytes from offset 0 written by the last upload and not wiped yet.
    pub(crate) used: u64,
    /// Frames since the last upload larger than [`KEEP_STAGING_BYTES`], or since the last shrink.
    pub(crate) frames_since_large: u32,
}

// By hand, since a derive would require `B: Default`.
impl<B> Default for Staging<B> {
    fn default() -> Self {
        Self {
            buffer: None,
            used: 0,
            frames_since_large: 0,
        }
    }
}

impl<B: StagingBuffer> Staging<B> {
    /// Wipes the bytes of the last upload.
    ///
    /// # Safety
    ///
    /// The GPU has finished with those bytes: the frame's fence was waited on, or the device is
    /// idle.
    pub unsafe fn wipe_used(&mut self) {
        if let Some(buffer) = &mut self.buffer {
            // SAFETY: the GPU has finished with these bytes, by this function's contract.
            unsafe { buffer.wipe_front(self.used) };
        }
        self.used = 0;
    }

    /// Wipes the last upload, then writes `regions`, `bytes` bytes in all. Returns the buffer to
    /// copy from.
    ///
    /// `ensure(buffer, bytes, shrink)` makes the buffer large enough, and smaller when `shrink` is
    /// set. When it fails, nothing is written or counted.
    ///
    /// # Safety
    ///
    /// The frame's fence was waited on, so the GPU has finished with this slot's buffer.
    pub(crate) unsafe fn stage_into<'a>(
        &mut self,
        bytes: u64,
        regions: impl Iterator<Item = &'a CopyRegion<'a>>,
        ensure: impl FnOnce(&mut Option<B>, u64, bool) -> Result<(), RenderError>,
    ) -> Result<Option<&B>, RenderError> {
        // SAFETY: the GPU has finished with the last upload, by this function's contract.
        unsafe { self.wipe_used() };
        let shrink = self.shrink_due(bytes);
        if bytes > 0 {
            ensure(&mut self.buffer, bytes, shrink)?;
        }
        let Some(buffer) = &mut self.buffer else {
            return Ok(None);
        };
        self.used = bytes;
        for r in regions {
            // SAFETY: the frame's fence was waited on, by this function's contract, and a buffer
            // `ensure` just made was never submitted.
            unsafe { buffer.write(r.offset, r.data) };
        }
        Ok(Some(buffer))
    }

    /// Counts this frame and returns whether its upload should shrink the buffer.
    fn shrink_due(&mut self, bytes: u64) -> bool {
        if bytes > KEEP_STAGING_BYTES {
            self.frames_since_large = 0;
            return false;
        }
        self.frames_since_large = self.frames_since_large.saturating_add(1);
        let grown = self
            .buffer
            .as_ref()
            .is_some_and(|b| b.size() > KEEP_STAGING_BYTES);
        let due = bytes > 0 && grown && self.frames_since_large >= STAGING_SHRINK_AFTER_FRAMES;
        if due {
            self.frames_since_large = 0;
        }
        due
    }
}
