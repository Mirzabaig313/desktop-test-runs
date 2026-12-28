//! How a frame goes through Direct3D 11: which half of the ring it uses, what a late swap chain
//! means, when the screen is stale and what an error does to later frames. The Direct3D calls sit
//! behind [`D3dOps`], so every path is tested without a device. The twin of `metal/flow/mod.rs` and
//! `vulkan/flow/mod.rs`.

use crate::backend::{FrameStats, RenderError, TextureUpload, WARN_ACQUIRE_TIMEOUT};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::Size;
use crate::upload_plan::queue_uploads;

#[cfg(test)]
mod tests;

/// The back buffers of the swap chain.
pub(crate) const BUFFER_COUNT: u32 = 2;

/// The Direct3D side of a frame, called by [`D3dLoop`] in this order.
pub(crate) trait D3dOps {
    /// Waits until no queued draw reads `half` of the ring and the output can take a frame.
    /// `Ok(false)` is late.
    fn wait_frame(&mut self, half: usize) -> Result<bool, RenderError>;
    /// Draws the frame with its instances in `half` of the ring, and presents it.
    fn encode_and_present(
        &mut self,
        half: usize,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError>;
    fn warn(&mut self, kind: &'static str);
}

#[derive(Default)]
pub(crate) struct D3dLoop {
    half: usize,
    /// Uploads no frame has applied.
    pending: Vec<TextureUpload>,
    /// No frame runs after this error.
    poisoned: Option<RenderError>,
    presented: u64,
    /// The size the host asked for has no area.
    no_area: bool,
    /// The last frame was skipped, so the screen does not show it.
    skipped: bool,
    /// The device's largest texture side.
    max_side: u32,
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

impl D3dLoop {
    pub(crate) fn new(max_side: u32) -> D3dLoop {
        D3dLoop {
            max_side,
            ..D3dLoop::default()
        }
    }

    /// Draws one frame. A frame whose wait is late is skipped with default stats, and its uploads
    /// wait for the next one. A size without area skips the frame with no warning.
    ///
    /// After an error every later draw returns the same error, and the caller drops the renderer.
    pub(crate) fn draw(
        &mut self,
        ops: &mut impl D3dOps,
        uploads: Vec<TextureUpload>,
    ) -> Result<FrameStats, RenderError> {
        if let Some(error) = &self.poisoned {
            return Err(copy_of(error));
        }
        self.queue(uploads);
        if self.no_area {
            return Ok(FrameStats::default());
        }
        match ops.wait_frame(self.half) {
            Ok(true) => {}
            Ok(false) => {
                ops.warn(WARN_ACQUIRE_TIMEOUT);
                self.skipped = true;
                return Ok(FrameStats::default());
            }
            Err(error) => return Err(self.poison(error)),
        }
        match ops.encode_and_present(self.half, &self.pending) {
            Ok(stats) => {
                self.pending.clear();
                self.half = (self.half + 1) % FRAMES_IN_FLIGHT as usize;
                self.presented += 1;
                self.skipped = false;
                Ok(stats)
            }
            Err(error) => Err(self.poison(error)),
        }
    }

    /// Draws the last scene again when the frame on screen is stale, with the uploads that wait.
    pub(crate) fn redraw(
        &mut self,
        ops: &mut impl D3dOps,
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

    /// Whether the screen does not show the last frame.
    pub(crate) fn stale(&self) -> bool {
        !self.no_area && self.skipped
    }

    pub(crate) fn set_size(&mut self, size: Size) {
        self.no_area = size.w == 0 || size.h == 0;
    }

    /// 0 while the size has no area, when nothing is drawn.
    pub(crate) fn purge_image_count(&self) -> u32 {
        if self.no_area { 0 } else { BUFFER_COUNT }
    }

    pub(crate) fn presented(&self) -> u64 {
        self.presented
    }

    /// Whether a frame was presented since the count was `before`.
    pub(crate) fn presented_since(&self, before: u64) -> bool {
        self.presented > before
    }

    /// Queues `uploads` without checking their picture steps. Returns whether any upload waits.
    pub(crate) fn queue(&mut self, uploads: Vec<TextureUpload>) -> bool {
        queue_uploads(&mut self.pending, uploads, self.max_side);
        !self.pending.is_empty()
    }

    /// The uploads no frame has applied.
    pub(crate) fn pending_mut(&mut self) -> &mut Vec<TextureUpload> {
        &mut self.pending
    }

    fn poison(&mut self, error: RenderError) -> RenderError {
        self.poisoned = Some(copy_of(&error));
        error
    }
}
