//! How a frame goes through the Metal queue: which slot it uses, what a late slot or drawable
//! means, when the screen is stale and what an error does to later frames. The Metal calls sit
//! behind [`MetalOps`], so every path is tested without a device. The twin of `vulkan/flow/mod.rs`.

use super::MAX_TEXTURE_SIDE_PX;
use super::backend::MAX_DRAWABLES;
use crate::backend::{
    FrameStats, RenderError, TextureUpload, WARN_ACQUIRE_TIMEOUT, WARN_FENCE_TIMEOUT,
};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::Size;
use crate::upload_plan::queue_uploads;

/// `MTLCommandBufferError::NotPermitted`: the system refuses GPU work to the app, as iOS does in
/// the background.
pub(crate) const NOT_PERMITTED: i32 = 7;

/// The Metal side of a frame, called by [`MetalLoop`] in this order.
pub(crate) trait MetalOps {
    /// Waits for `slot`'s last frame. `Ok(false)` is a timeout. A frame that writes an atlas waits
    /// for every slot, the one of the oldest frame first.
    fn wait_slot(&mut self, slot: usize) -> Result<bool, RenderError>;
    /// Takes the texture this frame draws into. `Ok(None)` when the layer has no drawable in time.
    fn begin(&mut self) -> Result<Option<Begun>, RenderError>;
    fn encode_and_commit(
        &mut self,
        slot: usize,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError>;
    fn warn(&mut self, kind: &'static str);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Begun {
    /// The texture does not have the size the host asked for. The frame is still presented, and the
    /// screen is stale after it.
    pub(crate) size_differs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BufferState {
    /// Committed or running: it has not ended.
    Pending,
    Completed,
    /// Holds the `NSError` code.
    Failed(i32),
}

/// Whether a slot may be used again. The buffer's status decides before the event: a signal may or
/// may not run after an earlier command failed. [`NOT_PERMITTED`] is `SurfaceLost`, after which the
/// host drops the backend and waits for a new surface.
pub(crate) fn slot_ready(signalled: bool, state: BufferState) -> Result<bool, RenderError> {
    match state {
        BufferState::Failed(NOT_PERMITTED) => Err(RenderError::SurfaceLost),
        BufferState::Failed(code) => Err(RenderError::Device(code)),
        BufferState::Completed => Ok(true),
        BufferState::Pending => Ok(signalled),
    }
}

/// [`slot_ready`] for a wait after which cleared memory is freed. A buffer that has not ended can
/// still fail, whatever the event says.
pub(crate) fn slot_ended(state: BufferState) -> Result<bool, RenderError> {
    slot_ready(false, state)
}

/// Whether the GPU is done with a slot, given what [`slot_ready`] returned. A failed buffer has
/// ended.
pub(crate) fn slot_idle(ready: &Result<bool, RenderError>) -> bool {
    !matches!(ready, Ok(false))
}

#[derive(Default)]
pub(crate) struct MetalLoop {
    slot: usize,
    /// Uploads no frame has encoded.
    pending: Vec<TextureUpload>,
    /// No frame runs after this error.
    poisoned: Option<RenderError>,
    /// Frames committed, each with its present.
    committed: u64,
    /// The size the host asked for has no area.
    no_area: bool,
    /// The last frame was skipped, so the screen does not show it.
    skipped: bool,
    /// The last committed frame went to a drawable of another size than the host asked for.
    mismatched: bool,
}

/// `RenderError` is not `Clone`.
fn copy_of(error: &RenderError) -> RenderError {
    match error {
        RenderError::Unsupported(what) => RenderError::Unsupported(what),
        RenderError::SurfaceLost => RenderError::SurfaceLost,
        RenderError::OutOfDate => RenderError::OutOfDate,
        RenderError::Device(code) => RenderError::Device(*code),
    }
}

impl MetalLoop {
    /// Draws one frame. A frame whose slot or drawable is late is skipped with default stats, and
    /// its uploads wait for the next one. A size without area skips the frame with no warning.
    ///
    /// After an error every later draw returns the same error, and the caller drops the renderer.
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
        // The CPU writes the atlases, so no frame that reads them may still run.
        let writes_atlas = self.pending.iter().any(|step| step.atlas().is_some());
        let slots = FRAMES_IN_FLIGHT as usize;
        let waits = if writes_atlas { slots } else { 1 };
        // This slot's frame is the oldest. A wait reads the frame's GPU time, and the glass budget
        // needs those in the order the frames were drawn.
        for after in 0..waits {
            match ops.wait_slot((slot + after) % slots) {
                Ok(true) => {}
                Ok(false) => return Ok(self.skip(ops, WARN_FENCE_TIMEOUT)),
                Err(error) => return Err(self.poison(error)),
            }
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

    /// Draws the last scene again when the frame on screen is stale, with the uploads that wait.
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

    /// Whether the screen may not show the last frame as drawn. An app that draws only on change
    /// sends no further frame, so the caller redraws.
    pub(crate) fn stale(&self) -> bool {
        !self.no_area && (self.skipped || self.mismatched)
    }

    pub(crate) fn set_size(&mut self, size: Size) {
        self.no_area = size.w == 0 || size.h == 0;
    }

    /// 0 while the size has no area, when no drawable is asked for.
    pub(crate) fn purge_image_count(&self) -> u32 {
        if self.no_area { 0 } else { MAX_DRAWABLES }
    }

    /// Whether a frame was committed since the count was `before`. A skipped frame is not.
    pub(crate) fn committed_since(&self, before: u64) -> bool {
        self.committed > before
    }

    /// Queues `uploads` without checking their picture steps. Returns whether any upload waits.
    pub(crate) fn queue(&mut self, uploads: Vec<TextureUpload>) -> bool {
        queue_uploads(&mut self.pending, uploads, MAX_TEXTURE_SIDE_PX);
        !self.pending.is_empty()
    }

    /// The uploads no frame has encoded.
    pub(crate) fn pending_mut(&mut self) -> &mut Vec<TextureUpload> {
        &mut self.pending
    }

    fn skip(&mut self, ops: &mut impl MetalOps, warning: &'static str) -> FrameStats {
        ops.warn(warning);
        self.skipped = true;
        FrameStats::default()
    }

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
