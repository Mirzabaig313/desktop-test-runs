//! The Metal renderer for tests and tools (Apple targets only): draws a [`Scene`] off-screen and
//! reads the image back. With the crate's `glass` feature it runs the glass pass, as `render_glass`
//! of [`reference`](mod@crate::testing::reference) does. Without it, glass surfaces
//! are drawn as their fallback quads, as [`render`](crate::testing::reference::render) does.
//!
//! Keep one [`Renderer`] for all frames of a scene: the text painter sends its uploads a frame at a
//! time, and a new renderer has empty atlases. Drop the renderer after any `Err`.
//!
//! The code of a [`RenderError::Device`] is one of these:
//!
//! - `-2147483648` (`i32::MIN`): a surface side of 0 or above 16,384 px, or an object Metal did not
//!   make.
//! - `-2147483647`: the frame did not finish in time.
//! - `-2147483646`: a command buffer failed with no `NSError`.
//! - Any other value: the `NSError` code of a failed command buffer or shader compile.

use crate::backend::{RenderError, TextureUpload};
use crate::color::Rgba;
use crate::geometry::Size;
use crate::metal::{SKIP_VARIABLE, skip_missing_device};
use crate::report::FrameReport;
use crate::scene::Scene;
use crate::testing::reference::Image;

#[cfg(test)]
mod tests;

/// Whether the warning says that a glass surface is past a bound of the glass pass.
#[cfg(any(test, feature = "glass"))]
fn is_glass_bound(kind: &str) -> bool {
    crate::draw_plan::glass::BOUND_WARNINGS.contains(&kind)
}

#[cfg(not(any(test, feature = "glass")))]
fn is_glass_bound(_: &str) -> bool {
    false
}

/// A Metal renderer for one surface size.
pub struct Renderer {
    inner: crate::metal::Renderer,
}

impl Renderer {
    /// A renderer for a surface of `surface` pixels. `Ok(None)` only when there is no Metal device
    /// and the environment variable `FRAMEBIND_METAL_TESTS` is `skip`, which also prints a line.
    ///
    /// # Errors
    /// - `Unsupported("metal")`: there is no Metal device.
    /// - `Device(i32::MIN)`: a side is 0 or above 16,384 px, or Metal did not make an object.
    /// - `Device` with another code: a shader did not compile.
    pub fn new(surface: Size) -> Result<Option<Renderer>, RenderError> {
        let made = crate::metal::Renderer::new(surface);
        let value = std::env::var(SKIP_VARIABLE).ok();
        Ok(
            skip_missing_device(value.as_deref(), made)?.map(|mut inner| {
                inner.set_report(true);
                Renderer { inner }
            }),
        )
    }

    /// Draws `scene` over `clear` and returns the frame's pixels. Each wait for the GPU lasts at
    /// most 1 s.
    ///
    /// # Errors
    /// The errors of drawing and of the readback, `Unsupported("metal no unread frame")` when the
    /// frame was skipped, and `Unsupported(kind)` for the frame's first warning. A renderer reports
    /// a kind of warning at most once per 600 frames, so a later frame may lack one. A glass
    /// surface past a bound of the glass pass is no error: it draws its fallback, as the reference
    /// does.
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
        match warnings.iter().find(|w| !is_glass_bound(w.kind)) {
            Some(warning) => Err(RenderError::Unsupported(warning.kind)),
            None => Ok(image),
        }
    }

    /// The next frame draws and blurs every glass backdrop again. A measurement uses it to time a
    /// frame both ways.
    pub fn forget_glass_backdrops(&mut self) {
        self.inner.forget_glass_backdrops();
    }

    /// The renderer's report, with the cost of `scene`, the last one drawn. Its GPU times are those
    /// of a draw two or three before the latest, so draw the scene a few times first.
    pub fn frame_report(&self, scene: &Scene) -> FrameReport {
        let report = self.inner.frame_report(Some(scene));
        report.expect("`new` turned the report on")
    }
}
