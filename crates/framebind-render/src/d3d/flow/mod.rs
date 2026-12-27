//! How a frame goes through Direct3D 11: which half of the ring it packs into, what a late swap chain
//! means, when the frame on screen is stale, and what an error means for the frames after it. Pure:
//! the Direct3D calls sit behind [`D3dOps`], so every path is tested without a device (the twin of
//! `metal/flow/mod.rs` and `vulkan/flow/mod.rs`).

use crate::backend::{FrameStats, RenderError, TextureUpload, WARN_ACQUIRE_TIMEOUT};
use crate::frame::FRAMES_IN_FLIGHT;
use crate::geometry::Size;
use crate::upload_plan::queue_uploads;

#[cfg(test)]
mod tests;

/// The back buffers of the swap chain. A purge presents at most this minus one times, since the
/// buffer on screen shows the kept scene already.
pub(crate) const BUFFER_COUNT: u32 = 2;

/// The Direct3D side of a frame, called by [`D3dLoop`] in order.
pub(crate) trait D3dOps {
    /// Waits until no queued draw reads ring half `half` and the output can take a frame, each at most
    /// `LATENCY_WAIT_MS`. `Ok(false)` is late: the frame is skipped.
    fn wait_frame(&mut self, half: usize) -> Result<bool, RenderError>;
    /// Applies `uploads`, draws the frame with its instances in ring half `half`, and presents it.
    fn encode_and_present(
        &mut self,
        half: usize,
        uploads: &[TextureUpload],
    ) -> Result<FrameStats, RenderError>;
    /// Notes a non-fatal condition.
    fn warn(&mut self, kind: &'static str);
}

/// What carries over from one frame to the next.
#[derive(Default)]
pub(crate) struct D3dLoop {
    /// The ring half the next frame packs into, once the last frame that used it is done.
    half: usize,
    /// Uploads no frame has applied; a skipped frame keeps them for the next one.
    pending: Vec<TextureUpload>,
    /// The error after which no frame may run: a removed device fails every later call.
    poisoned: Option<RenderError>,
    /// Frames presented so far.
    presented: u64,
    /// The size the host asked for has no area: nothing is drawn.
    no_area: bool,
    /// The last frame was skipped, so the screen does not show it.
    skipped: bool,
    /// The upload checks' largest texture side, from the device's feature level.
    max_side: u32,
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

impl D3dLoop {
    /// A loop whose upload checks refuse a texture side past `max_side`.
    pub(crate) fn new(max_side: u32) -> D3dLoop {
        D3dLoop {
            max_side,
            ..D3dLoop::default()
        }
    }

    /// Draws one frame. A frame whose wait is late is skipped with `AcquireTimeout`: it returns
    /// default stats, and its uploads wait for the next frame. A size without area skips the frame
    /// before the wait, with no warning.
    ///
    /// An error from the wait or from encoding poisons the loop: every later draw fails at once with
    /// the same error and calls nothing, and the caller drops the renderer.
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

    /// Draws the last scene again when the frame on screen is stale ([`D3dLoop::stale`]) and
    /// `has_scene` says one is kept; otherwise nothing.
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

    /// Whether the last frame may not be on screen: it was skipped while the size has an area.
    pub(crate) fn stale(&self) -> bool {
        !self.no_area && self.skipped
    }

    /// Records the size the host asks for: a size without area draws nothing.
    pub(crate) fn set_size(&mut self, size: Size) {
        self.no_area = size.w == 0 || size.h == 0;
    }

    /// How many images a purge counts: [`BUFFER_COUNT`], or 0 while the size has no area, when
    /// nothing is drawn.
    pub(crate) fn purge_image_count(&self) -> u32 {
        if self.no_area { 0 } else { BUFFER_COUNT }
    }

    /// How many frames were presented.
    pub(crate) fn presented(&self) -> u64 {
        self.presented
    }

    /// Whether a frame was presented since the count was `before`.
    pub(crate) fn presented_since(&self, before: u64) -> bool {
        self.presented > before
    }

    /// Queues `uploads` after the ones no frame has applied, their picture steps unchecked; whether
    /// any waits now.
    pub(crate) fn queue(&mut self, uploads: Vec<TextureUpload>) -> bool {
        queue_uploads(&mut self.pending, uploads, self.max_side);
        !self.pending.is_empty()
    }

    /// The uploads no frame has applied, for the renderer to queue through the picture plan and for a
    /// purge to take out the releases it carried out.
    pub(crate) fn pending_mut(&mut self) -> &mut Vec<TextureUpload> {
        &mut self.pending
    }

    fn poison(&mut self, error: RenderError) -> RenderError {
        self.poisoned = Some(copy_of(&error));
        error
    }
}
