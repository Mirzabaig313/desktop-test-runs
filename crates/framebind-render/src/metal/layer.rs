//! The layer output: draws into a drawable of a `CAMetalLayer` and presents it.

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

/// The timeout of `nextDrawable`, which cannot be changed.
const DRAWABLE_WAIT: Duration = Duration::from_secs(1);

pub(crate) struct LayerOutput {
    layer: Retained<CAMetalLayer>,
    /// The size the host asked for last.
    wanted: Size,
    /// The size of the texture the frame draws into.
    size: Size,
    /// Held from `begin` to `end_frame` only: the layer runs out of drawables when one is kept
    /// longer. The command buffer retains it from the present on.
    drawable: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
    /// Core Animation keeps a configured layer alive after its last release, so a weak reference
    /// cannot show that the output was dropped.
    #[cfg(test)]
    _drop_count: DropCount,
}

#[cfg(test)]
thread_local! {
    static DROPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
struct DropCount;

#[cfg(test)]
impl Drop for DropCount {
    fn drop(&mut self) {
        DROPPED.with(|total| total.set(total.get() + 1));
    }
}

/// How many layer outputs were dropped on this thread while `f` ran.
#[cfg(test)]
pub(super) fn dropped_by(f: impl FnOnce()) -> usize {
    DROPPED.with(|total| total.set(0));
    f();
    DROPPED.with(std::cell::Cell::get)
}

impl LayerOutput {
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

    pub(crate) fn resize(&mut self, wanted: Size) {
        self.wanted = wanted;
    }
}

fn texture_size(texture: &ProtocolObject<dyn MTLTexture>) -> Size {
    let side = |pixels: usize| u32::try_from(pixels).unwrap_or(u32::MAX);
    Size {
        w: side(texture.width()),
        h: side(texture.height()),
    }
}

impl Output for LayerOutput {
    /// `Ok(None)` when the layer has no drawable in time, and without asking when the backend's
    /// deadline is nearer than [`DRAWABLE_WAIT`].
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

    /// The GPU does not read the layer, and the caller of `MetalBackend::new` keeps its own
    /// reference.
    fn drops_while_busy(&self) -> bool {
        true
    }
}
