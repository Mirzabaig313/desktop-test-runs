//! The path of a frame through the swapchain: fence wait, acquire, submit and present, and what
//! each result means for the next frame. The Vulkan calls are behind [`FrameOps`].

use ash::vk;

use super::select::{frame_is_stale, is_wait_timeout, suboptimal_needs_recreate};
use super::{FRAMES_IN_FLIGHT, WARN_ACQUIRE_TIMEOUT, WARN_FENCE_TIMEOUT, vk_err};
use crate::backend::{FrameStats, RenderError, TextureUpload};
use crate::geometry::Size;

/// The Vulkan side of a frame. [`FrameLoop`] calls it in the order Vulkan requires.
pub(crate) trait FrameOps {
    /// Replaces the swapchain for the surface's current size. There is none while the surface has
    /// no area.
    fn recreate_swapchain(&mut self) -> Result<(), RenderError>;
    fn swapchain_extent(&self) -> Option<(u32, u32)>;
    /// The surface's current extent, `u32::MAX` when the swapchain decides.
    fn surface_extent(&mut self) -> Result<(u32, u32), RenderError>;
    /// Waits at most `WAIT_TIMEOUT_NS`.
    fn wait_fence(&mut self, frame: usize) -> Result<(), vk::Result>;
    /// Acquires the next image. Returns its index and whether the swapchain is suboptimal.
    ///
    /// # Safety
    /// Frame `frame`'s semaphore is unsignalled: its fence was waited on, and no acquire has
    /// signalled it since.
    unsafe fn acquire(&mut self, frame: usize) -> Result<(u32, bool), vk::Result>;
    /// Records frame `frame` into `image` and submits it.
    ///
    /// # Safety
    /// Frame `frame`'s fence was waited on, and `image` was acquired with its semaphore.
    unsafe fn submit(
        &mut self,
        frame: usize,
        image: u32,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError>;
    /// Presents `image`. Returns whether the swapchain is suboptimal.
    ///
    /// # Safety
    /// `image` was just submitted.
    unsafe fn present(&mut self, image: u32) -> Result<bool, vk::Result>;
    /// The frame in `image` was presented and joins the damage history.
    fn commit_frame(&mut self, _image: u32) {}
    /// The frame did not reach the screen, so the next one redraws in full.
    fn fail_frame(&mut self) {}
    /// Puts back an image that will not be presented.
    ///
    /// # Safety
    /// `image` was acquired with frame `frame`'s semaphore, and the frame's submit failed.
    unsafe fn abandon(&mut self, frame: usize, image: u32);
    /// Counts a warning.
    fn warn(&mut self, kind: &'static str);
}

#[derive(Default)]
pub(crate) struct FrameLoop {
    recreate: bool,
    /// The swapchain reported `SUBOPTIMAL` although the surface still has its size. Android reports
    /// it in every frame while the window is rotated, so this saves asking the surface each time.
    suboptimal_ok: bool,
    /// The slot of the next frame.
    frame: usize,
    /// The last frame was skipped, so the screen does not show it.
    skipped: bool,
    /// Uploads not yet recorded. A skipped frame leaves them for the next one.
    pub pending: Vec<TextureUpload>,
    /// A submit or present failed after its image was acquired. The semaphore may still be
    /// signalled and the fence reset, so no later frame may use them.
    poisoned: bool,
    presented: u64,
}

/// What every draw returns once the loop is poisoned.
const POISONED: RenderError = RenderError::Device(vk::Result::ERROR_UNKNOWN.as_raw());

impl FrameLoop {
    /// Draws one frame. A frame whose fence or image does not come in time is skipped and returns
    /// default stats.
    ///
    /// An error after the acquire poisons the loop: every later draw fails with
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
            // Before the acquire, so the fence and the uploads stay as they are.
            Err(r) if is_wait_timeout(r) => return Ok(self.skip(ops, WARN_FENCE_TIMEOUT)),
            Err(r) => return Err(vk_err(r)),
        }
        let Some(image) = self.acquire(ops, fi)? else {
            return Ok(FrameStats::default());
        };
        // SAFETY: the fence was waited on, and `image` was acquired with this frame's semaphore.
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
            // Also for an out-of-date present, which is no error of this function.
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

    /// Draws the last frame again when it was skipped or the surface's size changed. Otherwise it
    /// does nothing, and the caller asks again later, since the surface reports a new size late
    /// after a rotation.
    pub fn redraw(&mut self, ops: &mut impl FrameOps) -> Result<FrameStats, RenderError> {
        if self.poisoned {
            return Err(POISONED);
        }
        // A skipped frame is drawn in any case. The draw finds an outdated swapchain itself.
        if !self.recreate
            && !self.skipped
            && let Some(swapchain) = ops.swapchain_extent()
        {
            let current = ops.surface_extent()?;
            // An undefined extent counts as unchanged.
            if !suboptimal_needs_recreate(current, swapchain) {
                return Ok(FrameStats::default());
            }
            self.recreate = true;
        }
        self.draw(ops)
    }

    /// Whether the last frame may not be on screen as drawn.
    pub fn stale(&self, swapchain_extent: Option<(u32, u32)>, wanted: Size) -> bool {
        (self.skipped && swapchain_extent.is_some())
            || frame_is_stale(self.recreate, swapchain_extent, wanted)
    }

    /// How many frames were presented, redraws included.
    pub fn presented(&self) -> u64 {
        self.presented
    }

    /// The swapchain was replaced, by this loop or by a resize.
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

    /// Acquires an image. An out-of-date swapchain is replaced once. `None` when there is nothing
    /// to draw to or no image came in time.
    fn acquire(&mut self, ops: &mut impl FrameOps, fi: usize) -> Result<Option<u32>, RenderError> {
        for attempt in 0..2 {
            if ops.swapchain_extent().is_none() {
                return Ok(None);
            }
            // SAFETY: the fence was waited on, and an acquire that failed or timed out leaves the
            // semaphore unsignalled.
            match unsafe { ops.acquire(fi) } {
                Ok((image, suboptimal)) => {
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
        // Out of date again right after a new swapchain. The next draw starts over.
        self.recreate = true;
        self.skipped = true;
        Err(RenderError::OutOfDate)
    }

    /// Asks for a new swapchain only when the surface's size changed. It never fails, since the
    /// acquired image must still be presented. A failed size check only schedules the new
    /// swapchain.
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
