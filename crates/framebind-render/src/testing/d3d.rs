//! The Direct3D 11 renderer for tests and tools: draws a [`Scene`] off-screen on a Direct3D 11
//! device and reads the image back. It is test support, as
//! [`reference`](mod@crate::testing::reference) is, and exists on Windows only.
//!
//! It draws the position-coordinate shader set with every glass surface as its fallback quad, the
//! routing of [`render`](crate::testing::reference::render). Keep one handle for a scene's frames:
//! the text painter's uploads arrive a frame at a time, and a new handle starts with empty atlases.
//!
//! A [`RenderError::Device`](crate::backend::RenderError::Device) code is the `HRESULT` of the call
//! that failed, never a text; `0x887A0027` (`DXGI_ERROR_WAIT_TIMEOUT`) is the readback's wait ending
//! before the frame did. A build with no bytecode for a shader is
//! `Unsupported("d3d shaders not compiled")` at `new`. A failure the draw finds is returned by every
//! later call; one the readback finds is not, so drop the renderer after any `Err`.

use crate::backend::{RenderError, TextureUpload};
use crate::color::Rgba;
use crate::d3d::D3dDevice;
use crate::d3d::output::Offscreen;
use crate::geometry::Size;
use crate::scene::Scene;
use crate::testing::reference::Image;

/// A Direct3D 11 renderer for one surface size, on one device.
pub struct Renderer {
    inner: crate::d3d::renderer::Renderer<Offscreen>,
}

impl Renderer {
    /// A renderer for a surface of `surface` on `device`: the GPU's adapter, or WARP.
    ///
    /// # Errors
    /// A side of 0 or past the device's largest texture is `Device(E_INVALIDARG)`; a build with no
    /// bytecode is `Unsupported`; any failure to open the device or to make the renderer's objects is
    /// `Device` with its `HRESULT`.
    pub fn new(surface: Size, device: D3dDevice) -> Result<Renderer, RenderError> {
        let inner = crate::d3d::renderer::open_offscreen(surface, device)?;
        Ok(Renderer { inner })
    }

    /// Draws `scene` over `clear` and returns the frame's pixels.
    ///
    /// A noted warning is `Err(Unsupported(kind))` for the first warning of the frame. A warning kind
    /// is reported the first time and then at most once per 600 frames on one renderer, so a caller
    /// drops the renderer after an `Err`.
    ///
    /// # Errors
    /// The errors of drawing and of the readback, as above.
    pub fn draw(
        &mut self,
        scene: &Scene,
        uploads: Vec<TextureUpload>,
        clear: Rgba,
    ) -> Result<Image, RenderError> {
        self.inner.draw(scene, uploads, clear)?;
        let image = self.inner.read_image();
        // Taken on every call that reaches the readback, so while the caller drops the renderer after
        // an `Err` a warning belongs to its own frame and not to the next one.
        let warnings = self.inner.take_warnings();
        let image = image?;
        match warnings.first() {
            Some(warning) => Err(RenderError::Unsupported(warning.kind)),
            None => Ok(image),
        }
    }
}
