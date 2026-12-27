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

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use framebind_render::backend::RenderBackend;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;

use crate::host::{AccessibilitySync, HostCore};

/// How long [`SurfaceSlot::leave_screen`] may take from its start, in milliseconds: the renderer's
/// waits end by then. Apple gives an app about five seconds for its move to the background.
pub const MAX_LEAVE_MS: u32 = 3_000;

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
    /// The app left the screen ([`SurfaceSlot::leave_screen`]) and has not returned.
    away: bool,
    /// The app left the screen at least once: the frames into a new surface are checked
    /// ([`HostCore::check_next_frames`]).
    has_left: bool,
}

impl<W> Default for SurfaceSlot<W> {
    fn default() -> Self {
        SurfaceSlot {
            window: None,
            away: false,
            has_left: false,
        }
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

    /// The move to the background on a platform that refuses GPU work there (an iPhone), in this
    /// order: the masked frame and the purge ([`HostCore::foreground`]), a wait of at most `timeout`
    /// until both have run, and the surface let go as [`Self::release`] does. The backend is gone
    /// when this returns, so nothing of the app reaches the GPU until a surface is attached again.
    ///
    /// Returns whether the masked frame was committed and the GPU completed it, which is not yet a
    /// frame the user has seen. False: the surface may still show an earlier one, with a secret the
    /// user had revealed. True when no surface was attached.
    ///
    /// `timeout` ends the first wait. The release then lets the backend's running step end and its
    /// drop clear what the purge did not; a frame that waits is dropped. [`MAX_LEAVE_MS`] after the
    /// start the backend's waits are over too, when it can cut them, and what it could not clear by
    /// then it keeps for the next one.
    ///
    /// A panic in the app's own code during the move goes on to the caller after the wipe and the
    /// release.
    pub fn leave_screen(
        &mut self,
        host: &mut HostCore,
        accessibility: &mut impl AccessibilitySync,
        timeout: Duration,
    ) -> bool {
        self.away = true;
        self.has_left = true;
        host.end_renderer_by(Instant::now() + Duration::from_millis(u64::from(MAX_LEAVE_MS)));
        let moved = catch_unwind(AssertUnwindSafe(|| host.foreground(false, accessibility)));
        let completed = host.finish_masked_frame(timeout);
        self.release(host);
        if let Err(payload) = moved {
            resume_unwind(payload);
        }
        completed
    }

    /// Whether the app left the screen with [`Self::leave_screen`] and has not returned: the caller
    /// attaches no surface then.
    pub fn is_away(&self) -> bool {
        self.away
    }

    /// The app is on the screen again ([`HostCore::foreground`]). After a [`Self::leave_screen`] the
    /// caller attaches a surface next, whose first frame draws all of the app again. A system can refuse
    /// that frame's GPU work, so from then on the first frames of each new surface are full repaints
    /// until the renderer would have found that out and stopped; then the page rests.
    pub fn return_to_screen(
        &mut self,
        host: &mut HostCore,
        accessibility: &mut impl AccessibilitySync,
    ) {
        self.away = false;
        host.foreground(true, accessibility);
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
        if self.has_left {
            host.check_next_frames();
        }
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
