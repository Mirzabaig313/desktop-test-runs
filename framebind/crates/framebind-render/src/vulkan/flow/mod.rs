//! How one frame goes through the swapchain: the fence wait, the image acquire, the submit and
//! the present, and what each of their results means for this frame and the next. Pure: the
//! Vulkan calls sit behind [`FrameOps`], so every path is tested without a GPU.

use ash::vk;

use super::select::{frame_is_stale, is_wait_timeout, suboptimal_needs_recreate};
use super::{FRAMES_IN_FLIGHT, WARN_ACQUIRE_TIMEOUT, WARN_FENCE_TIMEOUT, vk_err};
use crate::backend::{FrameStats, RenderError, TextureUpload};
use crate::geometry::Size;

/// The Vulkan side of a frame, called by [`FrameLoop`] in the order Vulkan requires.
pub(crate) trait FrameOps {
    /// Replaces the swapchain for the surface's current size (no swapchain while the surface
    /// has no area).
    fn recreate_swapchain(&mut self) -> Result<(), RenderError>;
    /// The swapchain's extent; `None` without a swapchain.
    fn swapchain_extent(&self) -> Option<(u32, u32)>;
    /// The surface's current extent, as its capabilities report it (`u32::MAX` when the
    /// swapchain decides).
    fn surface_extent(&mut self) -> Result<(u32, u32), RenderError>;
    /// Waits for frame `frame`'s fence, at most `WAIT_TIMEOUT_NS`.
    fn wait_fence(&mut self, frame: usize) -> Result<(), vk::Result>;
    /// Acquires the next image, signalling frame `frame`'s semaphore; the image index and
    /// whether the swapchain is suboptimal.
    ///
    /// # Safety
    /// Frame `frame`'s semaphore is unsignalled: its fence was waited on, and no acquire has
    /// signalled it since.
    unsafe fn acquire(&mut self, frame: usize) -> Result<(u32, bool), vk::Result>;
    /// Records frame `frame` into `image`, applying `uploads`, and submits it.
    ///
    /// # Safety
    /// Frame `frame`'s fence was waited on, and `image` was acquired with its semaphore.
    unsafe fn submit(
        &mut self,
        frame: usize,
        image: u32,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError>;
    /// Presents `image`; whether the swapchain is suboptimal.
    ///
    /// # Safety
    /// `image` was just submitted.
    unsafe fn present(&mut self, image: u32) -> Result<bool, vk::Result>;
    /// The frame just submitted into `image` was presented (suboptimal included): it joins the
    /// damage history, and `image` keeps its number. Nothing for an implementation that tracks no
    /// damage, which is the default.
    fn commit_frame(&mut self, _image: u32) {}
    /// The frame whose `submit` ran did not reach the screen (its submit or its present failed,
    /// an out-of-date present included): it joins no history, and the next frame redraws in full.
    /// Nothing for an implementation that tracks no damage, which is the default.
    fn fail_frame(&mut self) {}
    /// Consumes the semaphore that the acquire of `image` signalled, then puts `image` back; it
    /// is never presented (where the device has present fences; otherwise nothing).
    ///
    /// # Safety
    /// `image` was acquired with frame `frame`'s semaphore, and the frame's submit failed: no
    /// submission has waited on the semaphore.
    unsafe fn abandon(&mut self, frame: usize, image: u32);
    /// Notes a non-fatal condition.
    fn warn(&mut self, kind: &'static str);
}

/// What carries over from one frame to the next.
#[derive(Default)]
pub(crate) struct FrameLoop {
    /// Recreate the swapchain before the next frame.
    recreate: bool,
    /// The current swapchain reported SUBOPTIMAL and the surface still had its size, so it is
    /// fine as it is. Android 10+ reports SUBOPTIMAL on every acquire and present while the
    /// pre-transform differs from the window's transform hint, so without this every
    /// landscape frame would ask the surface twice. Forgotten when the swapchain is replaced;
    /// a size change replaces it through a resize or `VK_ERROR_OUT_OF_DATE_KHR`.
    suboptimal_ok: bool,
    /// The frame in flight to use next.
    frame: usize,
    /// The last frame was skipped (its fence or image did not come in time), so the screen
    /// does not show it.
    skipped: bool,
    /// Atlas uploads not yet recorded; a skipped frame keeps them for the next one.
    pub pending: Vec<TextureUpload>,
    /// A submit or present failed after its image was acquired. The frame's semaphore may
    /// still be signalled and its fence reset, so no later frame may use them.
    poisoned: bool,
    /// Frames presented so far (see [`Self::presented`]).
    presented: u64,
}

/// What every draw returns once the loop is poisoned (see `FrameLoop::poisoned`).
const POISONED: RenderError = RenderError::Device(vk::Result::ERROR_UNKNOWN.as_raw());

impl FrameLoop {
    /// Draws one frame. A frame whose fence or image does not come in time is skipped: it
    /// returns default stats, and its uploads wait for the next frame.
    ///
    /// An error after the image was acquired (from the submit or the present) leaves the frame
    /// half done, so it poisons the loop: every later draw and redraw fails at once with
    /// `RenderError::Device`, and the caller should drop the backend.
    pub fn draw(&mut self, ops: &mut impl FrameOps) -> Result<FrameStats, RenderError> {
        if self.poisoned {
            return Err(POISONED);
        }
        if self.recreate || ops.swapchain_extent().is_none() {
            self.recreate_swapchain(ops)?;
        }
        let fi = self.frame;
        match ops.wait_fence(fi) {
            Ok(()) => {}
            // Skip before acquiring: the fence stays as it is and the uploads stay pending.
            Err(r) if is_wait_timeout(r) => return Ok(self.skip(ops, WARN_FENCE_TIMEOUT)),
            Err(r) => return Err(vk_err(r)),
        }
        let Some(image) = self.acquire(ops, fi)? else {
            return Ok(FrameStats::default());
        };
        // SAFETY: the fence was waited on and `image` acquired with this frame's semaphore.
        let submitted = unsafe { ops.submit(fi, image, &self.pending) };
        let stats = match submitted {
            Ok(stats) => stats,
            Err(error) => {
                self.poisoned = true;
                // The frame may have been hashed before it failed.
                ops.fail_frame();
                // SAFETY: `image` was acquired with this frame's semaphore, and the submit that
                // would have waited on it failed.
                unsafe { ops.abandon(fi, image) };
                return Err(error);
            }
        };
        self.pending.clear();
        self.skipped = false;
        self.frame = (fi + 1) % FRAMES_IN_FLIGHT as usize;
        // SAFETY: `image` was just submitted.
        let presented = unsafe { ops.present(image) };
        if presented.is_ok() {
            self.presented = self.presented.wrapping_add(1);
            ops.commit_frame(image);
        } else {
            // An out-of-date present returns `Ok` from this function below, but the frame never
            // reached the screen.
            ops.fail_frame();
        }
        match presented {
            Ok(true) => self.note_suboptimal(ops),
            Ok(false) => {}
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.recreate = true,
            Err(e) => {
                self.poisoned = true;
                return Err(vk_err(e));
            }
        }
        Ok(stats)
    }

    /// Draws a stale last frame again (see [`Self::stale`]), recreating the swapchain first
    /// only when a recreate is pending or the surface's size now differs from the
    /// swapchain's. When neither holds and the frame was not skipped, drawing it again would
    /// show the same thing, so nothing is done; the caller asks again a moment later, as the
    /// surface reports a new size late after a rotation.
    pub fn redraw(&mut self, ops: &mut impl FrameOps) -> Result<FrameStats, RenderError> {
        if self.poisoned {
            return Err(POISONED);
        }
        // A skipped frame is drawn as it is: the draw itself recreates the swapchain if
        // acquire or present find it outdated.
        if !self.recreate
            && !self.skipped
            && let Some(swapchain) = ops.swapchain_extent()
        {
            let current = ops.surface_extent()?;
            // An undefined current extent (the swapchain decides) counts as unchanged.
            if !suboptimal_needs_recreate(current, swapchain) {
                return Ok(FrameStats::default());
            }
            self.recreate = true;
        }
        self.draw(ops)
    }

    /// Whether the last frame may not be on screen as drawn: it was skipped while there was
    /// something to draw to, or it went to a swapchain that is due for recreation or was made
    /// at a size other than `wanted`.
    pub fn stale(&self, swapchain_extent: Option<(u32, u32)>, wanted: Size) -> bool {
        (self.skipped && swapchain_extent.is_some())
            || frame_is_stale(self.recreate, swapchain_extent, wanted)
    }

    /// How many frames were presented: their present went through (suboptimal included), so
    /// the presentation engine has the image. A skipped frame, a failed submit and a present
    /// that found the swapchain out of date do not count. Counts draws and redraws alike.
    pub fn presented(&self) -> u64 {
        self.presented
    }

    /// The swapchain was replaced (by this loop or by a resize).
    pub fn replaced(&mut self) {
        self.recreate = false;
        self.suboptimal_ok = false;
    }

    fn recreate_swapchain(&mut self, ops: &mut impl FrameOps) -> Result<(), RenderError> {
        ops.recreate_swapchain()?;
        self.replaced();
        Ok(())
    }

    fn skip(&mut self, ops: &mut impl FrameOps, warning: &'static str) -> FrameStats {
        ops.warn(warning);
        self.skipped = true;
        FrameStats::default()
    }

    /// Acquires an image, recreating the swapchain and retrying once if it is out of date.
    /// `None` when there is nothing to draw to, or no image came in time.
    fn acquire(&mut self, ops: &mut impl FrameOps, fi: usize) -> Result<Option<u32>, RenderError> {
        for attempt in 0..2 {
            if ops.swapchain_extent().is_none() {
                return Ok(None);
            }
            // The timeout bounds the usual case only: some Android 11 (API 30-31) drivers
            // ignore a finite timeout and block until an image is free (see `WAIT_TIMEOUT_NS`).
            // SAFETY: the fence was waited on, and a failed or timed-out acquire leaves the
            // semaphore unsignalled.
            match unsafe { ops.acquire(fi) } {
                Ok((image, suboptimal)) => {
                    // Draw this frame anyway; recreate before the next one if the size changed.
                    if suboptimal {
                        self.note_suboptimal(ops);
                    }
                    return Ok(Some(image));
                }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) if attempt == 0 => {
                    self.recreate_swapchain(ops)?
                }
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => break,
                Err(e) if is_wait_timeout(e) => {
                    self.skip(ops, WARN_ACQUIRE_TIMEOUT);
                    return Ok(None);
                }
                Err(e) => return Err(vk_err(e)),
            }
        }
        // Still out of date after a fresh swapchain: nothing reached the screen. Mark the
        // frame skipped and the swapchain for recreation, so the frame counts as stale and the
        // next draw or redraw starts over.
        self.recreate = true;
        self.skipped = true;
        Err(RenderError::OutOfDate)
    }

    /// Handles `VK_SUBOPTIMAL_KHR` from acquire or present: flags the swapchain for
    /// recreation only when the surface size changed (see [`suboptimal_needs_recreate`]), and
    /// otherwise remembers that this swapchain is fine (see `suboptimal_ok`). Never fails: it
    /// runs with an image acquired, which must be submitted and presented, so a failed size
    /// check only schedules a recreate (which reports a lost surface itself).
    fn note_suboptimal(&mut self, ops: &mut impl FrameOps) {
        if self.suboptimal_ok || self.recreate {
            return;
        }
        let Some(swapchain) = ops.swapchain_extent() else {
            return;
        };
        match ops.surface_extent() {
            Ok(current) if !suboptimal_needs_recreate(current, swapchain) => {
                self.suboptimal_ok = true
            }
            Ok(_) | Err(_) => self.recreate = true,
        }
    }
}

#[cfg(test)]
mod tests;
