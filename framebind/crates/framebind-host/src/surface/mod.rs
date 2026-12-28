//! The window the renderer draws to, and the move to another one.
//!
//! Android can replace a window's surface while it stays valid, and then reports only
//! `surfaceChanged`, with the same Java `Surface` over a new native window. So every change names
//! its window: the same one is a resize, another one a new surface.
//!
//! Each window value holds one reference to the native window. The backend that draws into it is
//! always dropped, on the render thread, before that reference is released.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use framebind_render::backend::RenderBackend;
use framebind_render::geometry::Size;
use framebind_render::renderer_config::RendererConfig;

use crate::host::{AccessibilitySync, HostCore};

/// The most time [`SurfaceSlot::leave_screen`] may take, in milliseconds. Apple gives an app about
/// five seconds to move to the background.
pub const MAX_LEAVE_MS: u32 = 3_000;

/// A reference to the native window a surface draws into.
pub trait SurfaceWindow {
    /// Whether `other` is the same native window.
    fn same_window(&self, other: &Self) -> bool;
}

/// The native window of the platform's surface, from `lookup`. A null surface gives `None` without
/// a call, since the lookup needs a live one.
pub fn window_from_surface<W>(
    surface_is_null: bool,
    lookup: impl FnOnce() -> Option<W>,
) -> Option<W> {
    if surface_is_null {
        return None;
    }
    lookup()
}

/// The result of [`SurfaceSlot::change`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// The same window, with a new size.
    Resized,
    /// Another window. A new backend draws into it.
    Reattached,
}

/// The window the renderer draws into, if any.
pub struct SurfaceSlot<W> {
    window: Option<W>,
    /// The app left the screen ([`SurfaceSlot::leave_screen`]) and has not returned.
    away: bool,
    /// The app has left the screen before, so the first frames of a new surface are checked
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

    /// Stops drawing. The render thread drops the backend before the window's reference is
    /// released.
    pub fn release(&mut self, host: &mut HostCore) {
        host.detach();
        self.window = None;
    }

    /// Moves to the background on a platform that refuses GPU work there (an iPhone). It hands over
    /// the masked frame and the purge ([`HostCore::foreground`]), waits at most `timeout` for both,
    /// and releases the surface. Nothing reaches the GPU after that until a surface is attached.
    ///
    /// Returns whether the GPU completed the masked frame, or `true` when no surface was attached.
    /// After `false` the surface may still show an earlier frame, with a secret the user had
    /// revealed.
    ///
    /// What the purge did not clear is cleared by the backend's drop, or kept for the next backend
    /// if that takes longer than [`MAX_LEAVE_MS`] from the start.
    ///
    /// A panic in the app's code goes on to the caller after the wipe and the release.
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

    /// Whether the app left with [`Self::leave_screen`] and has not returned. Attach no surface
    /// then.
    pub fn is_away(&self) -> bool {
        self.away
    }

    /// Returns the app to the screen ([`HostCore::foreground`]). Attach a surface next.
    ///
    /// The system can refuse the GPU work of the first frames after a return, so the first frames
    /// of each later surface are full repaints until the renderer would have noticed.
    pub fn return_to_screen(
        &mut self,
        host: &mut HostCore,
        accessibility: &mut impl AccessibilitySync,
    ) {
        self.away = false;
        host.foreground(true, accessibility);
    }

    /// Attaches a new surface: releases the old one, then draws into `window` with the backend that
    /// `make` creates. If `make` fails, nothing is attached and `window` is released.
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

    /// Handles `surfaceChanged`. The same window is resized. Another one, or the first, is a new
    /// surface as in [`Self::create`].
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
