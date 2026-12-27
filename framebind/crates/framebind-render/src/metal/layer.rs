//! The layer output: the drawable of a `CAMetalLayer` a frame is drawn into, and the present of
//! that drawable.

use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLTexture};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};

use super::METAL_ALLOCATION_FAILED;
use super::device::Gpu;
use super::output::{Acquired, Output};
use crate::backend::RenderError;
use crate::geometry::Size;

/// How long `nextDrawable` can wait: the layer's own timeout (`allowsNextDrawableTimeout`), which
/// cannot be shortened.
const DRAWABLE_WAIT: Duration = Duration::from_secs(1);

/// The drawable of the layer for the frame in flight, and the sizes it is compared by.
pub(crate) struct LayerOutput {
    layer: Retained<CAMetalLayer>,
    /// The size the host asked for last.
    wanted: Size,
    /// The size of the texture the frame in flight draws into.
    size: Size,
    /// The drawable `begin` took, until `end_frame`: the command buffer retains it from the
    /// present on, and no drawable outlives its frame's pool, or the layer runs out of them.
    drawable: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
    /// Counts the drops of this output in tests: Core Animation keeps a configured layer alive
    /// after its last release, so a weak reference cannot show that the output was dropped.
    #[cfg(test)]
    _drop_count: DropCount,
}

#[cfg(test)]
thread_local! {
    static DROPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A field that counts its own drop on this thread, for [`dropped_by`].
#[cfg(test)]
struct DropCount;

#[cfg(test)]
impl Drop for DropCount {
    fn drop(&mut self) {
        DROPPED.with(|total| total.set(total.get() + 1));
    }
}

/// The layer outputs dropped on this thread while `f` runs.
#[cfg(test)]
pub(super) fn dropped_by(f: impl FnOnce()) -> usize {
    DROPPED.with(|total| total.set(0));
    f();
    DROPPED.with(std::cell::Cell::get)
}

impl LayerOutput {
    /// An output over `layer`, which the caller has set up (`MetalBackend::new`).
    pub(crate) fn new(layer: Retained<CAMetalLayer>, wanted: Size) -> LayerOutput {
        LayerOutput {
            layer,
            wanted,
            size: wanted,
            drawable: None,
            #[cfg(test)]
            _drop_count: DropCount,
        }
    }

    /// Records the size the host asks for: drawables of another size make the frame stale.
    pub(crate) fn resize(&mut self, wanted: Size) {
        self.wanted = wanted;
    }
}

/// The size of `texture` in pixels, each side cut to `u32`.
fn texture_size(texture: &ProtocolObject<dyn MTLTexture>) -> Size {
    let side = |pixels: usize| u32::try_from(pixels).unwrap_or(u32::MAX);
    Size {
        w: side(texture.width()),
        h: side(texture.height()),
    }
}

impl Output for LayerOutput {
    /// The next drawable of the layer: `Ok(None)` when it gives none within its timeout
    /// ([`DRAWABLE_WAIT`]), and, without asking, when the backend is to have ended before that wait
    /// could. Called inside the frame's autorelease pool.
    fn begin(&mut self, gpu: &Gpu) -> Result<Option<Acquired>, RenderError> {
        self.drawable = None;
        if gpu.deadline.time_left(DRAWABLE_WAIT) < DRAWABLE_WAIT {
            return Ok(None);
        }
        let Some(drawable) = self.layer.nextDrawable() else {
            return Ok(None);
        };
        let texture = drawable.texture();
        self.size = texture_size(&texture);
        self.drawable = Some(drawable);
        Ok(Some(Acquired {
            texture,
            size_differs: self.size != self.wanted,
        }))
    }

    /// Encodes `presentDrawable:` into `command_buffer`, after the render pass and before the
    /// buffer is committed.
    fn finish(
        &mut self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError> {
        let drawable = self
            .drawable
            .as_deref()
            .ok_or(RenderError::Device(METAL_ALLOCATION_FAILED))?;
        command_buffer.presentDrawable(ProtocolObject::from_ref(drawable));
        Ok(())
    }

    fn end_frame(&mut self) {
        self.drawable = None;
    }

    fn size(&self) -> Size {
        self.size
    }

    /// The layer is a retained object the GPU does not read, and releasing ours drops one
    /// reference only: the caller's reference keeps the layer alive (`MetalBackend::new`'s
    /// `# Safety`), so releasing ours is safe at any time.
    fn drops_while_busy(&self) -> bool {
        true
    }
}
