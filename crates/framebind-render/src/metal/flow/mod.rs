//! How a frame goes through the Metal queue: which slot it uses, what a late slot or a late
//! drawable means, when the frame on screen is stale, and what an error means for the frames
//! after it. Pure: the Metal calls sit behind [`MetalOps`], so every path is tested without a
//! device (the twin of `vulkan/flow/mod.rs`).

use super::MAX_TEXTURE_SIDE_PX;
use super::backend::MAX_DRAWABLES;
use crate::backend::{
    FrameStats, RenderError, TextureUpload, WARN_ACQUIRE_TIMEOUT, WARN_FENCE_TIMEOUT,
};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::Size;
use crate::upload_plan::queue_uploads;

/// The `NSError` code of `MTLCommandBufferError::NotPermitted`: what a command buffer reports
/// when the system refuses GPU work to the app (an iOS app in the background). A test pins it to
/// the binding's value.
pub(crate) const NOT_PERMITTED: i32 = 7;

/// The Metal side of a frame, called by [`MetalLoop`] in the order the queue requires.
pub(crate) trait MetalOps {
    /// Waits for slot `slot`'s last frame to finish, at most `WAIT_TIMEOUT_MS`. `Ok(false)` is a
    /// timeout; a slot that never held a frame is ready at once.
    fn wait_slot(&mut self, slot: usize) -> Result<bool, RenderError>;
    /// Takes the texture this frame draws into, after the slot's wait. `Ok(None)` is "late": the
    /// layer gave no drawable in time, so the frame is skipped.
    fn begin(&mut self) -> Result<Option<Begun>, RenderError>;
    /// Encodes the frame into slot `slot` with `uploads` and commits it.
    fn encode_and_commit(
        &mut self,
        slot: usize,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError>;
    /// Notes a non-fatal condition.
    fn warn(&mut self, kind: &'static str);
}

/// What `begin` knows of the texture it took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Begun {
    /// The texture's size is not the size the host asked for last: the frame still draws and is
    /// presented, and the loop marks the screen stale.
    pub(crate) size_differs: bool,
}

/// What a slot's last command buffer reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BufferState {
    /// Committed or running: it has not ended.
    Pending,
    /// Ended without an error.
    Completed,
    /// Ended with an error whose `NSError` code is held.
    Failed(i32),
}

/// Whether a slot may be used again, from its event wait and its last command buffer. A failed
/// buffer is an error whether or not the event signalled: an encoded signal may or may not run
/// after an earlier command failed, so the buffer's own status decides. [`NOT_PERMITTED`] is
/// `SurfaceLost` (the host drops the backend and waits for a new surface), any other code a
/// `Device` error. A buffer that completed is ready whether or not the wait saw its signal.
pub(crate) fn slot_ready(signalled: bool, state: BufferState) -> Result<bool, RenderError> {
    match state {
        BufferState::Failed(NOT_PERMITTED) => Err(RenderError::SurfaceLost),
        BufferState::Failed(code) => Err(RenderError::Device(code)),
        BufferState::Completed => Ok(true),
        BufferState::Pending => Ok(signalled),
    }
}

/// [`slot_ready`] for a wait whose end frees or trusts memory a command buffer cleared: an open buffer is
/// not ready whatever the event says, since it can still end in an error.
pub(crate) fn slot_ended(state: BufferState) -> Result<bool, RenderError> {
    slot_ready(false, state)
}

/// Whether the GPU is done with a slot, from `ready`, the result of [`slot_ready`]: ready and
/// failed slots are both done (a failed buffer has ended), only a slot still running is not.
pub(crate) fn slot_idle(ready: &Result<bool, RenderError>) -> bool {
    !matches!(ready, Ok(false))
}

/// What carries over from one frame to the next.
#[derive(Default)]
pub(crate) struct MetalLoop {
    /// The slot to use next.
    slot: usize,
    /// Atlas uploads no frame has encoded; a skipped frame keeps them for the next one.
    pending: Vec<TextureUpload>,
    /// The error after which no frame may run: the slot's command buffer or its event may be in
    /// a state no later frame can rely on.
    poisoned: Option<RenderError>,
    /// Frames committed so far; each one carries its present, so this is the presented count.
    committed: u64,
    /// The size the host asked for has no area: no drawable is asked for.
    no_area: bool,
    /// The last frame was skipped (its slot or its drawable did not come in time), so the screen
    /// does not show it.
    skipped: bool,
    /// The last committed frame went to a drawable of another size than the one asked for.
    mismatched: bool,
}

/// A second value of the same error: `RenderError` is not `Clone`.
fn copy_of(error: &RenderError) -> RenderError {
    match error {
        RenderError::Unsupported(what) => RenderError::Unsupported(what),
        RenderError::SurfaceLost => RenderError::SurfaceLost,
        RenderError::OutOfDate => RenderError::OutOfDate,
        RenderError::Device(code) => RenderError::Device(*code),
    }
}

impl MetalLoop {
    /// Draws one frame. A frame whose slot or drawable is late is skipped: it returns default
    /// stats, and its uploads wait for the next frame. A size without area skips the frame
    /// before the wait, with no warning.
    ///
    /// An error from the wait, from `begin` or from encoding poisons the loop: every later draw
    /// fails at once with the same error and calls nothing, and the caller drops the renderer.
    pub(crate) fn draw(
        &mut self,
        ops: &mut impl MetalOps,
        uploads: Vec<TextureUpload>,
    ) -> Result<FrameStats, RenderError> {
        if let Some(error) = &self.poisoned {
            return Err(copy_of(error));
        }
        self.queue(uploads);
        if self.no_area {
            return Ok(FrameStats::default());
        }
        let slot = self.slot;
        match ops.wait_slot(slot) {
            Ok(true) => {}
            Ok(false) => return Ok(self.skip(ops, WARN_FENCE_TIMEOUT)),
            Err(error) => return Err(self.poison(error)),
        }
        let begun = match ops.begin() {
            Ok(Some(begun)) => begun,
            Ok(None) => return Ok(self.skip(ops, WARN_ACQUIRE_TIMEOUT)),
            Err(error) => return Err(self.poison(error)),
        };
        match ops.encode_and_commit(slot, &self.pending) {
            Ok(stats) => {
                self.pending.clear();
                self.slot = (slot + 1) % FRAMES_IN_FLIGHT as usize;
                self.committed += 1;
                self.skipped = false;
                self.mismatched = begun.size_differs;
                Ok(stats)
            }
            Err(error) => Err(self.poison(error)),
        }
    }

    /// Draws the last scene again when the frame on screen is stale ([`MetalLoop::stale`]) and
    /// `has_scene` says one is kept; otherwise nothing, since drawing it again would show the
    /// same thing. The frame carries no uploads: the ones that wait go with it.
    pub(crate) fn redraw(
        &mut self,
        ops: &mut impl MetalOps,
        has_scene: bool,
    ) -> Result<FrameStats, RenderError> {
        if let Some(error) = &self.poisoned {
            return Err(copy_of(error));
        }
        if !has_scene || !self.stale() {
            return Ok(FrameStats::default());
        }
        self.draw(ops, Vec::new())
    }

    /// Whether the last frame may not be on screen as drawn: it was skipped while the size has
    /// an area, or it went to a drawable of another size than the one asked for. An app that
    /// draws only on change sends no further frame, so the caller redraws.
    pub(crate) fn stale(&self) -> bool {
        !self.no_area && (self.skipped || self.mismatched)
    }

    /// Records the size the host asks for: a size without area asks for no drawable.
    pub(crate) fn set_size(&mut self, size: Size) {
        self.no_area = size.w == 0 || size.h == 0;
    }

    /// How many images a purge counts: `MAX_DRAWABLES` (the drawables a layer keeps), or 0 while
    /// the size has no area, when no drawable is asked for.
    pub(crate) fn purge_image_count(&self) -> u32 {
        if self.no_area { 0 } else { MAX_DRAWABLES }
    }

    /// Whether a frame was committed since the committed count was `before`. A frame skipped for
    /// a late slot or drawable commits nothing, so it did not reach the screen.
    pub(crate) fn committed_since(&self, before: u64) -> bool {
        self.committed > before
    }

    /// Queues `uploads` after the ones no frame has encoded, their picture steps unchecked; whether
    /// any waits now.
    pub(crate) fn queue(&mut self, uploads: Vec<TextureUpload>) -> bool {
        queue_uploads(&mut self.pending, uploads, MAX_TEXTURE_SIDE_PX);
        !self.pending.is_empty()
    }

    /// The uploads no frame has encoded, for the renderer to queue through the picture plan
    /// (`RenderCore::queue_uploads`) and for a purge to take the releases out it carried out.
    pub(crate) fn pending_mut(&mut self) -> &mut Vec<TextureUpload> {
        &mut self.pending
    }

    fn skip(&mut self, ops: &mut impl MetalOps, warning: &'static str) -> FrameStats {
        ops.warn(warning);
        self.skipped = true;
        FrameStats::default()
    }

    /// How many frames were committed.
    pub(crate) fn committed(&self) -> u64 {
        self.committed
    }

    fn poison(&mut self, error: RenderError) -> RenderError {
        self.poisoned = Some(copy_of(&error));
        error
    }
}

#[cfg(test)]
mod tests;
