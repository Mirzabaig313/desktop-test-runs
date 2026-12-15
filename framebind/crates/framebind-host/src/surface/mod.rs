//! The window the renderer draws to, and how the host moves to another one.
//!
//! `HostActivity` draws into its window's own surface (`Window.takeSurface`). The window can
//! replace that surface while it stays valid (a new buffer queue after a quick stop and
//! restart), and then reports `surfaceChanged` only, with the same Java `Surface` object over
//! a new native window. So every change hands over the window it names: the same window is a
//! resize, another one a new surface, as `surfaceCreated` (which `NativeActivity` does too).
//!
//! Each window handed in holds one reference to the native window (taken by
//! `ANativeWindow_fromSurface`) and gives it back when dropped: one acquire, one release. The
//! backend drawing into a window is always dropped, on the render thread, before that window's
//! reference is released.

use framebind_render::backend::RenderBackend;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;

use crate::host::HostCore;

/// A reference to the native window a surface draws into.
pub trait SurfaceWindow {
    /// Whether `other` is the same native window.
    fn same_window(&self, other: &Self) -> bool;
}

/// The native window of the platform's surface, from `lookup`, or `None` without calling it
/// when the surface reference is null: the platform side's argument is hostile input, and the
/// lookup needs a live surface.
pub fn window_from_surface<W>(
    surface_is_null: bool,
    lookup: impl FnOnce() -> Option<W>,
) -> Option<W> {
    if surface_is_null {
        return None;
    }
    lookup()
}

/// What [`SurfaceSlot::change`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// The same window: the swapchain follows the new size.
    Resized,
    /// Another window: the old one was released and a new backend draws into this one.
    Reattached,
}

/// The window the host's renderer draws into, if any.
pub struct SurfaceSlot<W> {
    window: Option<W>,
}

impl<W> Default for SurfaceSlot<W> {
    fn default() -> Self {
        SurfaceSlot { window: None }
    }
}

impl<W: SurfaceWindow> SurfaceSlot<W> {
    /// Whether a window is attached.
    pub fn is_attached(&self) -> bool {
        self.window.is_some()
    }

    /// Stops drawing: the render thread drops the backend (and `detach` returns only then),
    /// then the window's reference is released.
    pub fn release(&mut self, host: &mut HostCore) {
        host.detach();
        self.window = None;
    }

    /// A new surface (`surfaceCreated`): releases the old one, then attaches a backend `make`
    /// creates for `window` at `size`, with the config the host keeps for the app's renderer.
    /// When `make` fails, nothing is attached and `window` is released.
    pub fn create<E>(
        &mut self,
        host: &mut HostCore,
        window: W,
        size: Size,
        make: impl FnOnce(&W, Size, &RendererConfig) -> Result<Box<dyn RenderBackend>, E>,
    ) -> Result<(), E> {
        self.release(host);
        let backend = make(&window, size, &host.renderer_config())?;
        self.window = Some(window);
        host.attach(backend, size);
        Ok(())
    }

    /// `surfaceChanged`: the same window resizes; another window (a surface replaced while
    /// valid), or none attached yet, is a new surface, as [`Self::create`]. A window equal to
    /// the attached one is dropped at once, giving back the reference it holds.
    pub fn change<E>(
        &mut self,
        host: &mut HostCore,
        window: W,
        size: Size,
        make: impl FnOnce(&W, Size, &RendererConfig) -> Result<Box<dyn RenderBackend>, E>,
    ) -> Result<Changed, E> {
        if self
            .window
            .as_ref()
            .is_some_and(|current| current.same_window(&window))
        {
            drop(window);
            host.resize(size);
            return Ok(Changed::Resized);
        }
        self.create(host, window, size, make)
            .map(|()| Changed::Reattached)
    }
}

#[cfg(test)]
mod tests;
