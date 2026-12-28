//! Where a frame is drawn to: an off-screen texture or a layer's drawable.

use objc2::runtime::ProtocolObject;
use objc2_metal::MTLCommandBuffer;

use super::device::Gpu;
use super::owed::Texture;
use crate::backend::RenderError;
use crate::geometry::Size;

pub(crate) struct Acquired {
    pub(crate) texture: Texture,
    /// The texture does not have the size the host asked for last.
    pub(crate) size_differs: bool,
}

pub(crate) trait Output {
    /// Takes the texture this frame is drawn into. `Ok(None)` when there is none in time, and the
    /// frame is skipped.
    fn begin(&mut self, gpu: &Gpu) -> Result<Option<Acquired>, RenderError>;

    /// Encodes what follows the render pass: a readback copy or a present.
    fn finish(&mut self, buffer: &ProtocolObject<dyn MTLCommandBuffer>) -> Result<(), RenderError>;

    /// Lets go of what [`Output::begin`] took, however the frame ends, inside its autorelease pool.
    fn end_frame(&mut self) {}

    /// The size of the texture [`Output::begin`] took last.
    fn size(&self) -> Size;

    /// Adds the textures the output owns, for the renderer's drop to zero.
    fn add_textures(&self, _into: &mut Vec<Texture>) {}

    /// Whether the output may be dropped while the GPU still runs a frame, because it owns nothing
    /// that a running command buffer uses without a reference of its own. Otherwise it is leaked
    /// when the renderer's wait for the GPU fails.
    fn drops_while_busy(&self) -> bool {
        false
    }
}
