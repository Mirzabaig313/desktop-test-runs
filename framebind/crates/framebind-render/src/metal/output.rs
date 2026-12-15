//! Where a frame is drawn to and what follows its render pass: the one part of a frame the
//! off-screen renderer and a window's layer do differently.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLCommandBuffer, MTLTexture};

use super::device::Gpu;
use crate::backend::RenderError;
use crate::geometry::Size;

/// The texture [`Output::begin`] took for one frame.
pub(crate) struct Acquired {
    /// The texture the frame's render pass draws into.
    pub(crate) texture: Retained<ProtocolObject<dyn MTLTexture>>,
    /// Its size is not the size the host asked for last.
    pub(crate) size_differs: bool,
}

/// The texture a frame is drawn into and the steps after the render pass.
pub(crate) trait Output {
    /// Takes the texture this frame's render pass draws into. `Ok(None)` is "late": there is
    /// no texture this frame, and the loop skips it with a warning, keeping its uploads. After
    /// `Ok(Some(..))`, [`Output::size`] is the size of that texture.
    fn begin(&mut self, gpu: &Gpu) -> Result<Option<Acquired>, RenderError>;

    /// Encodes what follows the render pass into `buffer`: the readback copy for the off-screen
    /// output, the present of the drawable for a layer.
    fn finish(&mut self, buffer: &ProtocolObject<dyn MTLCommandBuffer>) -> Result<(), RenderError>;

    /// Lets go of what [`Output::begin`] took for the frame, on every way a frame ends, inside
    /// the frame's autorelease pool: a layer's drawable must not outlive its frame.
    fn end_frame(&mut self) {}

    /// The size of the texture a frame is drawn into, in pixels.
    fn size(&self) -> Size;

    /// Encodes a render pass that sets every texel of the textures the output owns to zero.
    fn encode_release(
        &self,
        command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<(), RenderError>;

    /// Keeps the textures the output owns alive for good, for a GPU that may still use them.
    fn leak_textures(&self);

    /// Whether the output may be dropped while the GPU still runs a committed frame: true only
    /// for an output that owns nothing a running command buffer reads or writes without its own
    /// reference. False, the default, makes the renderer's drop leave the output alone when its
    /// wait for the GPU fails, with its buffers unwiped.
    fn drops_while_busy(&self) -> bool {
        false
    }
}
