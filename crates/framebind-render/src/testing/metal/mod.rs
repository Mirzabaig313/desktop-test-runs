//! The Metal renderer for tests and tools: draws a [`Scene`] off-screen on a Metal device and
//! reads the image back. It is test support, as [`reference`](mod@reference) is, and exists on
//! Apple targets only.
//!
//! It draws the position-coordinate shader set only, the routing of
//! [`render`](crate::testing::reference::render). With the crate's `glass` feature it runs the glass
//! pass, as `render_glass` does; without it each glass surface is its fallback quad. Keep one handle for a scene's frames: the
//! text painter's uploads arrive a frame at a time, and a new handle starts with empty atlases.
//!
//! A [`RenderError::Device`](crate::backend::RenderError::Device) code holds Metal's own
//! number, never a text:
//!
//! - `-2147483648` (`i32::MIN`): a surface side of 0 or above 16,384 px, or a buffer, texture,
//!   queue, event, sampler, command buffer, encoder or function that Metal did not make.
//! - `-2147483647`: the wait for the frame's readback ended before the frame did.
//! - `-2147483646`: a command buffer that failed with no `NSError`.
//! - Any other value: the `NSError` code of a failed command buffer, or of a failed shader
//!   compile, which `new` returns.
//!
//! A failure the draw finds is returned by every later call; one the readback finds is not, so
//! drop the renderer after any `Err`.
//!
//! A `Device` code prints as "device error {code}".

use crate::backend::{RenderError, TextureUpload};
use crate::color::Rgba;
use crate::geometry::Size;
use crate::metal::{SKIP_VARIABLE, skip_missing_device};
use crate::report::FrameReport;
use crate::scene::Scene;
use crate::testing::reference::Image;

#[cfg(test)]
mod tests;

/// Whether the warning `kind` says that a glass surface is past a bound of the glass pass.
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
    /// A renderer for a surface of `surface`. `Ok(None)` only when there is no Metal device and
    /// the environment variable `FRAMEBIND_METAL_TESTS` is exactly `skip`; the call prints one
    /// line then. With no device and any other value it is `Err(Unsupported("metal"))`.
    ///
    /// # Errors
    /// A side of 0 or above 16,384 px is `Device(i32::MIN)`, before Metal is asked for anything.
    /// Any failure to open the device or to make the renderer's buffers, textures or shader
    /// library is an error too.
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
    /// A skipped frame (its slot was late) is
    /// `Err(Unsupported("metal no unread frame"))`, and a noted warning is
    /// `Err(Unsupported(kind))` for the first warning of the frame. A warning kind is reported
    /// the first time and then at most once per 600 frames on one renderer, so a caller drops the
    /// renderer after an `Err`. A warning belongs to its own frame only while the caller does
    /// that. A glass surface past one of the glass pass's bounds draws its fallback, which is what the
    /// reference draws too, so its warning is no error.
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
        // Taken on every call that reaches the readback, so while the caller drops the renderer
        // after an `Err` a warning belongs to its own frame and not to the next one.
        let warnings = self.inner.take_warnings();
        let image = image?;
        match warnings.iter().find(|w| !is_glass_bound(w.kind)) {
            Some(warning) => Err(RenderError::Unsupported(warning.kind)),
            None => Ok(image),
        }
    }

    /// Forgets every glass backdrop's key: the next frame draws and blurs each backdrop again, as a
    /// frame whose backdrop changed does. A measurement uses it to time the same frame both ways.
    pub fn forget_glass_backdrops(&mut self) {
        self.inner.forget_glass_backdrops();
    }

    /// The renderer's report, with the cost of `scene`, the last one drawn. Its GPU times are those of
    /// a draw two or three before the latest, so draw a frame that costs the same a few times before
    /// reading one.
    pub fn frame_report(&self, scene: &Scene) -> FrameReport {
        let report = self.inner.frame_report(Some(scene));
        report.expect("`new` turned the report on")
    }
}
