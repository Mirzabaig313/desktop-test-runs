//! The window's frame source: how a tick the driver wants is asked of the compositor, and the
//! rule of which thread touches the `wl_surface`.
//!
//! **The thread rule.** The render thread makes every request on the `wl_surface` from the
//! moment it is spawned until it is joined: `frame`, `commit`, and what the Vulkan driver sends
//! from its present (`attach`, `damage`, `commit`). The UI thread touches the surface only
//! before that (its creation, the first empty commit, the Vulkan surface and swapchain) and
//! after it (its destruction). A `wl_surface` holds pending state that any commit applies, and
//! nothing orders two threads: with `linux-drm-syncobj-v1`, a commit of ours between the
//! driver's first request of a present and its own commit can be a fatal protocol error
//! (`no_buffer`, `no_acquire_point` or `no_release_point`). One thread orders them without a lock, so the UI
//! thread never waits for a draw.
//!
//! **A tick.** [`FrameSource::ask`] (UI thread) sets one flag and hands the render thread a
//! surface call. Whichever comes first on the render thread takes the flag and sends
//! `wl_surface.frame`:
//!
//! - a present ([`FrameBackend`]): the request goes out before it, with no commit of its own, so
//!   the present's commit carries it. When nothing was presented (a skipped or failed frame), one
//!   commit follows, since the request applies only at a commit;
//! - the surface call, when the app wants a tick and no frame is drawn: the request and one
//!   commit with no buffer.
//!
//! The module is built on every target, with the surface behind [`FrameSurface`], so its tests
//! run on the build machine; `callback` is the Wayland half.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use framebind_host::host::HostCore;
use framebind_host::render_thread::SurfaceCall;
use framebind_render::backend::{
    Backend, FramePacket, FrameStats, Purge, RenderBackend, RenderError, Warning,
};
use framebind_render::geometry::Size;
use framebind_render::report::FrameReport;
use framebind_render::scene::Scene;

#[cfg(target_os = "linux")]
mod callback;

#[cfg(target_os = "linux")]
pub(crate) use callback::{Ticks, WaylandFrames};

/// What the frame source does with the window's surface. Called on the render thread only.
pub(crate) trait FrameSurface: Send + Sync + 'static {
    /// Asks for one tick, which applies at the surface's next commit.
    fn request_frame(&self);
    /// Commits the surface's pending state, with no buffer attached.
    fn commit(&self);
    /// Sends the requests that wait in the connection's buffer, without waiting for room.
    fn flush(&self);
}

/// The surface and the one tick wanted of it, shared by the UI and the render thread.
struct FrameRequests<S> {
    /// A tick is wanted and not asked of the compositor: at most one, as the driver asks for
    /// the next only after the last came.
    wanted: AtomicBool,
    surface: S,
}

impl<S: FrameSurface> FrameRequests<S> {
    /// Asks for the wanted tick when there is one; true when it did.
    fn request_wanted(&self) -> bool {
        let wanted = self.wanted.swap(false, Ordering::AcqRel);
        if wanted {
            self.surface.request_frame();
        }
        wanted
    }

    /// The surface call: a wanted tick that no present carried goes out with its own commit.
    fn send_alone(&self) {
        if self.request_wanted() {
            self.surface.commit();
            self.surface.flush();
        }
    }
}

/// The window's frame source, on the UI thread.
pub(crate) struct FrameSource<S> {
    requests: Arc<FrameRequests<S>>,
    /// `FrameRequests::send_alone`, made once so that asking makes no heap operation.
    send_alone: SurfaceCall,
}

impl<S: FrameSurface> FrameSource<S> {
    /// The frame source of `surface`, with no tick wanted.
    pub(crate) fn new(surface: S) -> FrameSource<S> {
        let requests = Arc::new(FrameRequests {
            wanted: AtomicBool::new(false),
            surface,
        });
        let shared = Arc::clone(&requests);
        FrameSource {
            requests,
            send_alone: Arc::new(move || shared.send_alone()),
        }
    }

    /// `inner`, with every present carrying the tick wanted at its time.
    pub(crate) fn backend(&self, inner: Box<dyn RenderBackend>) -> Box<dyn RenderBackend> {
        Box::new(FrameBackend {
            inner,
            requests: Arc::clone(&self.requests),
        })
    }

    /// Asks for one tick through `core`'s render thread: with the next present if one comes
    /// first, else alone. It waits for neither and makes no heap operation. Without a render
    /// thread no tick comes, and nothing draws that could use one.
    pub(crate) fn ask(&self, core: &HostCore) {
        self.requests.wanted.store(true, Ordering::Release);
        core.surface_call(Arc::clone(&self.send_alone));
    }
}

/// The window's backend: every call that presents goes through [`FrameBackend::present`]. Each
/// method of the two traits is passed on, the ones with a default body too: a default left here
/// would hide the inner backend's answer.
struct FrameBackend<S> {
    inner: Box<dyn RenderBackend>,
    requests: Arc<FrameRequests<S>>,
}

impl<S: FrameSurface> FrameBackend<S> {
    /// Runs `call`, which may present, with the wanted tick asked for before it. Every present
    /// ends with a flush: the driver flushes without waiting, so what did not fit in the socket
    /// would otherwise wait for a request that does not come.
    fn present<R>(&mut self, call: impl FnOnce(&mut dyn RenderBackend) -> R) -> R {
        let requested = self.requests.request_wanted();
        let before = self.inner.presented_frames();
        let answer = call(self.inner.as_mut());
        if requested && self.inner.presented_frames() == before {
            self.requests.surface.commit();
        }
        self.requests.surface.flush();
        answer
    }
}

impl<S: FrameSurface> Backend for FrameBackend<S> {
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        self.inner.resize(size)
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        self.present(|inner| inner.draw(frame))
    }

    fn draw_at(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        self.present(|inner| inner.draw_at(frame, desired_present_ns))
    }

    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        self.present(|inner| inner.purge(purge))
    }
}

impl<S: FrameSurface> RenderBackend for FrameBackend<S> {
    fn take_warnings(&mut self) -> Vec<Warning> {
        self.inner.take_warnings()
    }

    fn flush_warnings(&mut self) -> Vec<Warning> {
        self.inner.flush_warnings()
    }

    fn take_spare_scene(&mut self) -> Option<Scene> {
        self.inner.take_spare_scene()
    }

    fn stale(&self) -> bool {
        self.inner.stale()
    }

    fn redraw(&mut self) -> Result<FrameStats, RenderError> {
        self.present(|inner| inner.redraw())
    }

    fn presented_frames(&self) -> u64 {
        self.inner.presented_frames()
    }

    fn frame_report(&self) -> Option<FrameReport> {
        self.inner.frame_report()
    }

    fn take_replay_line(&mut self) -> Option<String> {
        self.inner.take_replay_line()
    }

    fn take_identity_line(&mut self) -> Option<String> {
        self.inner.take_identity_line()
    }

    fn take_retention_line(&mut self) -> Option<String> {
        self.inner.take_retention_line()
    }
}

#[cfg(test)]
mod tests;
