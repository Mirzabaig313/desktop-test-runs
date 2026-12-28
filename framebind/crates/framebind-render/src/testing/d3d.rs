//! The Direct3D 11 renderer for tests and tools (Windows only): draws a [`Scene`] off-screen and
//! reads the image back with the default renderer stages, the clamped set and the opaque path with
//! depth among them. Glass surfaces are drawn as their fallback quads, as
//! [`render`](crate::testing::reference::render) does.
//!
//! Keep one [`Renderer`] for all frames of a scene: the text painter sends its uploads a frame at a
//! time, and a new renderer has empty atlases. Drop the renderer after any `Err`.
//!
//! The code of a [`RenderError::Device`] is the `HRESULT` of
//! the call that failed. `0x887A0027` (`DXGI_ERROR_WAIT_TIMEOUT`) means that the frame did not
//! finish in time.

use crate::backend::{RenderError, TextureUpload};
use crate::color::Rgba;
use crate::d3d::D3dDevice;
use crate::d3d::output::Offscreen;
use crate::geometry::Size;
use crate::scene::Scene;
use crate::testing::reference::Image;

/// A Direct3D 11 renderer for one surface size.
pub struct Renderer {
    inner: crate::d3d::renderer::Renderer<Offscreen>,
}

impl Renderer {
    /// A renderer for a surface of `surface` pixels.
    ///
    /// # Errors
    /// - `Device(E_INVALIDARG)`: a side is 0 or past the device's largest texture.
    /// - `Unsupported("d3d shaders not compiled")`: this build holds no bytecode for a shader.
    /// - `Device` with another `HRESULT`: Direct3D refused the device or an object.
    pub fn new(surface: Size, device: D3dDevice) -> Result<Renderer, RenderError> {
        let config = crate::renderer_config::RendererConfig::new();
        let inner = crate::d3d::renderer::open_offscreen(surface, device, &config)?;
        Ok(Renderer { inner })
    }

    /// Draws `scene` over `clear` and returns the frame's pixels.
    ///
    /// # Errors
    /// The errors of drawing and of the readback, and `Unsupported(kind)` for the frame's first
    /// warning. A renderer reports a kind of warning at most once per 600 frames, so a later frame
    /// may lack one.
    pub fn draw(
        &mut self,
        scene: &Scene,
        uploads: Vec<TextureUpload>,
        clear: Rgba,
    ) -> Result<Image, RenderError> {
        self.inner.draw(scene, uploads, clear)?;
        let image = self.inner.read_image();
        // Taken before a readback error returns, so a warning never counts for the next frame.
        let warnings = self.inner.take_warnings();
        let image = image?;
        match warnings.first() {
            Some(warning) => Err(RenderError::Unsupported(warning.kind)),
            None => Ok(image),
        }
    }
}
