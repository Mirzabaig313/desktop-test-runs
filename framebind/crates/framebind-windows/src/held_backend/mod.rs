//! The backend the window's close drops on the render thread, before the thread is joined.
//!
//! A graphics driver may send the window a message from the render thread: while it presents, or
//! while it destroys its swap chain. Such a call waits for the window's thread to answer. The
//! join of `RenderThread::stop` does not let a sent message run, so a join that begins while the
//! render thread still holds the backend could wait for ever. So the close goes in two steps:
//!
//! 1. The client hands the render thread a surface call (`HostCore::surface_call`) that drops the
//!    backend there, between frames, and the UI thread waits for the drop in a wait that lets the
//!    messages sent to it run (`ReleaseEvent::wait_sent` in `event_loop::waits`, on Windows).
//! 2. Then the driver's close stops the render thread, which holds an empty [`HeldBackend`] and
//!    joins at once.
//!
//! The backend sits in a [`Release`] the render thread and the client share. The render thread
//! locks it: [`HeldBackend`]'s calls and the surface call both run there. The one other lock is
//! the UI thread's drop of the [`HeldBackend`] when the render thread could not be spawned, and
//! no render thread runs then. The lock is held for one call of the backend, never across a drop:
//! [`Release::drop_backend`] takes the backend out under it and drops it after.
//!
//! Each way the backend goes marks the release and calls its signal once: the surface call, the
//! render thread's own drop of its backend (a failed backend, the thread's end), or the UI
//! thread's drop of a backend whose render thread never started. A drop guard does both, so a
//! backend whose drop panics still releases the close's wait.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use framebind_host::render_thread::SurfaceCall;
use framebind_render::backend::{
    Backend, FramePacket, FrameStats, Purge, RenderBackend, RenderError, Warning,
};
use framebind_render::geometry::Size;
use framebind_render::report::FrameReport;
use framebind_render::scene::Scene;

#[cfg(test)]
mod tests;

/// What the client's close and the render thread share of one backend.
pub(crate) struct Release {
    backend: Mutex<Option<Box<dyn RenderBackend>>>,
    /// The backend's last count of presented frames, kept for the reads after its drop.
    presented: AtomicU64,
    released: AtomicBool,
    /// Called once, on the thread that dropped the backend.
    signal: Box<dyn Fn() + Send + Sync>,
}

impl Release {
    /// Whether the backend is gone.
    pub(crate) fn is_released(&self) -> bool {
        self.released.load(Ordering::Acquire)
    }

    /// The surface call that drops the backend on the render thread.
    pub(crate) fn drop_call(self: &Arc<Release>) -> SurfaceCall {
        let release = Arc::clone(self);
        Arc::new(move || release.drop_backend())
    }

    /// Takes the backend out and drops it, on the calling thread, once. The release is marked and
    /// signalled after the drop, also when the drop panics.
    fn drop_backend(&self) {
        let mut taken = self.lock().take();
        if taken.is_none() {
            return;
        }
        // Declared before the backend, so an unwind drops the backend first, then marks.
        let _released = Released(self);
        let backend = taken.take();
        if let Some(backend) = &backend {
            self.presented
                .store(backend.presented_frames(), Ordering::Relaxed);
        }
        drop(backend);
    }

    /// The render thread's lock. A panic in a backend's call poisons it; the backend is still
    /// there to drop, and no other code runs under the lock.
    fn lock(&self) -> MutexGuard<'_, Option<Box<dyn RenderBackend>>> {
        self.backend.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Marks its release and calls the release's signal when it drops, on unwind too.
struct Released<'a>(&'a Release);

impl Drop for Released<'_> {
    fn drop(&mut self) {
        self.0.released.store(true, Ordering::Release);
        (self.0.signal)();
    }
}

/// `backend` as the render thread's backend, and the release the client keeps of it. `signal`
/// runs once the backend is gone.
pub(crate) fn hold(
    backend: Box<dyn RenderBackend>,
    signal: Box<dyn Fn() + Send + Sync>,
) -> (HeldBackend, Arc<Release>) {
    let release = Arc::new(Release {
        presented: AtomicU64::new(backend.presented_frames()),
        backend: Mutex::new(Some(backend)),
        released: AtomicBool::new(false),
        signal,
    });
    (HeldBackend(Arc::clone(&release)), release)
}

/// The backend the render thread draws with: the one in its [`Release`], until that is dropped.
/// After the drop a draw is refused as a lost surface, and the rest does nothing.
pub(crate) struct HeldBackend(Arc<Release>);

impl Drop for HeldBackend {
    /// The render thread's own drop of its backend.
    fn drop(&mut self) {
        self.0.drop_backend();
    }
}

impl Backend for HeldBackend {
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        self.0.lock().as_mut().map_or(Ok(()), |b| b.resize(size))
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        match self.0.lock().as_mut() {
            Some(backend) => backend.draw(frame),
            None => Err(RenderError::SurfaceLost),
        }
    }

    fn draw_at(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        match self.0.lock().as_mut() {
            Some(backend) => backend.draw_at(frame, desired_present_ns),
            None => Err(RenderError::SurfaceLost),
        }
    }

    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        self.0.lock().as_mut().map_or(Ok(()), |b| b.purge(purge))
    }
}

impl RenderBackend for HeldBackend {
    fn take_warnings(&mut self) -> Vec<Warning> {
        self.0
            .lock()
            .as_mut()
            .map_or_else(Vec::new, |b| b.take_warnings())
    }

    fn flush_warnings(&mut self) -> Vec<Warning> {
        self.0
            .lock()
            .as_mut()
            .map_or_else(Vec::new, |b| b.flush_warnings())
    }

    fn take_spare_scene(&mut self) -> Option<Scene> {
        self.0.lock().as_mut()?.take_spare_scene()
    }

    fn stale(&self) -> bool {
        self.0.lock().as_ref().is_some_and(|b| b.stale())
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        match self.0.lock().as_mut() {
            Some(backend) => backend.redraw(),
            None => Err(RenderError::SurfaceLost),
        }
    }

    fn presented_frames(&self) -> u64 {
        match self.0.lock().as_ref() {
            Some(backend) => backend.presented_frames(),
            None => self.0.presented.load(Ordering::Relaxed),
        }
    }

    fn frame_report(&self) -> Option<FrameReport> {
        self.0.lock().as_ref()?.frame_report()
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_replay_line(&mut self) -> Option<String> {
        self.0.lock().as_mut()?.take_replay_line()
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_identity_line(&mut self) -> Option<String> {
        self.0.lock().as_mut()?.take_identity_line()
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_retention_line(&mut self) -> Option<String> {
        self.0.lock().as_mut()?.take_retention_line()
    }
}
