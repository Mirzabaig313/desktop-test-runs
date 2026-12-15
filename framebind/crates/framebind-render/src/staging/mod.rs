//! A frame's staging slot over any buffer type: how many bytes the last upload wrote, when they
//! are wiped, and when a grown buffer is shrunk. Vulkan's host-visible buffer and Metal's shared
//! buffer are the two buffer types. The wipe order and its call sites are in
//! `vulkan/staging/mod.rs`.

use crate::backend::RenderError;
use crate::upload_plan::CopyRegion;

#[cfg(test)]
mod tests;

/// The staging size a slot keeps: an upload of at most this many bytes is small, and a buffer
/// larger than this is shrunk back to it ([`STAGING_SHRINK_AFTER_FRAMES`]). It is also the
/// smallest buffer a slot makes.
pub(crate) const KEEP_STAGING_BYTES: u64 = 64 << 10;

/// How many frames on a slot must pass without an upload larger than [`KEEP_STAGING_BYTES`]
/// before its next upload replaces a larger buffer with a small one (about two seconds at
/// 60 Hz), so a steady stream of large uploads keeps its buffer.
pub(crate) const STAGING_SHRINK_AFTER_FRAMES: u32 = 120;

/// The size of the buffer a slot must replace its `current` one with to hold an upload of
/// `bytes` bytes, or `None` when the current buffer stays. The new size is `bytes` rounded up to
/// a power of two, at least [`KEEP_STAGING_BYTES`]. A slot with no buffer, or one smaller than
/// `bytes`, gets a new one; with `shrink`, so does one larger than the new size.
pub(crate) fn staging_size(bytes: u64, current: Option<u64>, shrink: bool) -> Option<u64> {
    let size = bytes.max(KEEP_STAGING_BYTES).next_power_of_two();
    let fits = |held: u64| held >= bytes && !(shrink && held > size);
    if current.is_some_and(fits) {
        None
    } else {
        Some(size)
    }
}

/// A buffer a staging slot writes uploads into: Vulkan's host-visible buffer, or Metal's shared
/// buffer.
pub(crate) trait StagingBuffer {
    /// The size in bytes.
    fn size(&self) -> u64;

    /// Zeroes the first `len` bytes (all of them when `len` is larger).
    ///
    /// # Safety
    /// No GPU command that is pending or not finished reads or writes those bytes.
    unsafe fn wipe_front(&mut self, len: u64);

    /// Copies `bytes` to `offset`; the range must lie inside the buffer.
    ///
    /// # Safety
    /// No GPU command that is pending or not finished reads the bytes it touches.
    unsafe fn write(&mut self, offset: u64, bytes: &[u8]);
}

/// One frame in flight's staging buffer and the bytes its last upload wrote.
pub(crate) struct Staging<B> {
    /// `None` until the frame's first upload.
    pub(crate) buffer: Option<B>,
    /// Bytes from offset 0 that the last upload wrote and no wipe has cleared since.
    pub(crate) used: u64,
    /// Frames on this slot since its last upload larger than [`KEEP_STAGING_BYTES`] (or
    /// since its last shrink).
    pub(crate) frames_since_large: u32,
}

// By hand: a derive would require `B: Default`, and a slot starts with no buffer.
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
    /// Wipes the bytes the last upload wrote, then counts none. Nothing when it wrote none.
    ///
    /// # Safety
    /// The GPU is done with those bytes: the frame's fence was waited on after the submission
    /// that copied them, or the device is idle.
    pub unsafe fn wipe_used(&mut self) {
        if let Some(buffer) = &mut self.buffer {
            // SAFETY: the GPU is done with the bytes the last upload wrote (this function's
            // contract: the fence wait or the idle device), so no submission reads them.
            unsafe { buffer.wipe_front(self.used) };
        }
        self.used = 0;
    }

    /// Prepares the slot for this frame's upload of `bytes` bytes and writes `regions` to it:
    /// wipes the last upload's bytes, lets `ensure` make the buffer hold `bytes` (it may
    /// replace it, destroying the old one, which wipes all of it), then writes. `ensure`'s
    /// third argument asks it to shrink a buffer larger than [`KEEP_STAGING_BYTES`]: true
    /// for a small upload once [`STAGING_SHRINK_AFTER_FRAMES`] frames have passed without a
    /// large one, so the replace happens only on a frame that uploads. Returns the buffer to copy from
    /// (`None` when there is none). The count is set before the writes, so bytes written are
    /// always counted; a failed `ensure` leaves nothing written and nothing counted.
    ///
    /// # Safety
    /// The frame's fence was waited on, so the GPU is done with this slot's buffer.
    pub(crate) unsafe fn stage_into<'a>(
        &mut self,
        bytes: u64,
        regions: impl Iterator<Item = &'a CopyRegion<'a>>,
        ensure: impl FnOnce(&mut Option<B>, u64, bool) -> Result<(), RenderError>,
    ) -> Result<Option<&B>, RenderError> {
        // SAFETY: the caller waited on the frame's fence, so the GPU is done with the bytes
        // the last upload wrote.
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
            // SAFETY: the frame's fence was waited on (this function's contract), so no
            // submission reads this slot's buffer; a buffer `ensure` just made was never
            // submitted.
            unsafe { buffer.write(r.offset, r.data) };
        }
        Ok(Some(buffer))
    }

    /// Counts this frame and says whether its upload of `bytes` should shrink the buffer.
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
