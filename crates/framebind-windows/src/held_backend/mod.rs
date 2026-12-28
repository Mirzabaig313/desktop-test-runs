//! Drops the render backend on the render thread before the window's close joins that thread.
//!
//! A graphics driver may send the window a message from the render thread, while it presents or
//! destroys its swap chain, and wait for the answer. `RenderThread::stop` does not handle messages
//! while it joins, so a join while the backend is alive could wait forever. The close therefore has
//! two steps:
//!
//! 1. A surface call drops the backend on the render thread. The UI thread waits for that and keeps
//!    answering sent messages (`ReleaseEvent::wait_sent`).
//! 2. The render thread is stopped. It holds an empty [`HeldBackend`] and ends at once.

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

/// What the close and the render thread share of one backend.
pub(crate) struct Release {
    backend: Mutex<Option<Box<dyn RenderBackend>>>,
    /// Kept up to date for reads after the backend's drop.
    presented: AtomicU64,
    released: AtomicBool,
    /// Called once, on the thread that dropped the backend.
    signal: Box<dyn Fn() + Send + Sync>,
}

impl Release {
    pub(crate) fn is_released(&self) -> bool {
        self.released.load(Ordering::Acquire)
    }

    /// The surface call that drops the backend on the render thread.
    pub(crate) fn drop_call(self: &Arc<Release>) -> SurfaceCall {
        let release = Arc::clone(self);
        Arc::new(move || release.drop_backend())
    }

    /// Drops the backend on the calling thread, once, and not under the lock. A backend that panics
    /// in its drop still marks the release, or the close would wait forever.
    fn drop_backend(&self) {
        let mut taken = self.lock().take();
        if taken.is_none() {
            return;
        }
        // Declared before the backend, so an unwind drops the backend first.
        let _released = Released(self);
        let backend = taken.take();
        if let Some(backend) = &backend {
            self.presented
                .store(backend.presented_frames(), Ordering::Relaxed);
        }
        drop(backend);
    }

    /// A panic in a backend's call poisons the lock. The backend can still be dropped.
    fn lock(&self) -> MutexGuard<'_, Option<Box<dyn RenderBackend>>> {
        self.backend.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Marks the release and signals it, also on unwind.
struct Released<'a>(&'a Release);

impl Drop for Released<'_> {
    fn drop(&mut self) {
        self.0.released.store(true, Ordering::Release);
        (self.0.signal)();
    }
}

/// `backend` for the render thread, and the release the window keeps. `signal` runs once the
/// backend is gone.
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

/// The render thread's backend. After the drop a draw is refused as a lost surface, and the other
/// calls do nothing.
pub(crate) struct HeldBackend(Arc<Release>);

impl Drop for HeldBackend {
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
