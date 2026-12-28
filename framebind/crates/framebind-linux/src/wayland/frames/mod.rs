//! Asks the compositor for ticks, and keeps presents in the background from blocking.
//!
//! **Threads.** From its start until it is joined, only the render thread makes requests on the
//! `wl_surface`. Any commit applies all pending state of a surface, so a commit from the UI thread
//! in the middle of the Vulkan driver's present can be a fatal protocol error under
//! `linux-drm-syncobj-v1`.
//!
//! **Ticks.** [`FrameSource::ask`] sets a flag and queues a call on the render thread. If a present
//! comes first, it takes the frame request along. Otherwise the call sends the request with an
//! empty commit.
//!
//! **Viewport.** A new destination waits for the first present whose buffer has the matching size,
//! so both apply in one commit. A mismatch would show a stretched frame.
//!
//! **Background.** Mesa's FIFO present waits without a limit until the frame before it was shown,
//! which never happens in a hidden window, and the close would then wait for the render thread. So
//! every present asks for a callback, and in the background a frame is drawn only once all of them
//! have come. Otherwise the frame is dropped, and the shell draws the masked frame on a later tick
//! (`crate::background`). A purge presents nothing in the background.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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
pub(crate) use callback::{Ticks, WaylandFrames, wait_for_compositor};

/// The requests on the window's surface. Called on the render thread only.
pub(crate) trait FrameSurface: Send + Sync + 'static {
    /// Asks for a tick with the next present, which also tells that the present was shown.
    fn request_frame(&self);
    /// Asks for a tick without a present. Does not count for [`FrameSurface::is_shown`], because a
    /// hidden window never gets it.
    fn request_tick(&self);
    /// Asks to be told that the next commit was shown, without a tick for the app.
    fn request_shown(&self);
    /// Whether every counted present was shown. May lag behind, but never says yes too early.
    fn is_shown(&self) -> bool;
    /// Commits without a new buffer.
    fn commit(&self);
    /// Sends buffered requests without waiting for room.
    fn flush(&self);
    /// Sets the surface's size in logical units. Applies at the next commit.
    fn set_destination(&self, width: i32, height: i32);
}

/// The protocol's value to unset the destination.
const UNSET: (i32, i32) = (-1, -1);

const NO_DESTINATION: u64 = 0;

/// A viewport destination and the buffer size it belongs to. All four sides fit 16 bits, so it can
/// be packed into one atomic.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Destination {
    /// In logical units.
    logical: (i32, i32),
    /// In physical pixels.
    buffer: Size,
}

impl Destination {
    /// `None` if a side is 0 or does not fit 16 bits. Never [`NO_DESTINATION`].
    fn pack(self) -> Option<u64> {
        let sides = [
            u32::try_from(self.logical.0).ok()?,
            u32::try_from(self.logical.1).ok()?,
            self.buffer.w,
            self.buffer.h,
        ];
        let mut packed = 0_u64;
        for side in sides {
            let side = u16::try_from(side).ok().filter(|side| *side >= 1)?;
            packed = packed << 16 | u64::from(side);
        }
        Some(packed)
    }

    /// The reverse of [`Destination::pack`].
    fn unpack(packed: u64) -> Destination {
        let side = |shift: u32| (packed >> shift) & u64::from(u16::MAX);
        let small = |shift: u32| u32::try_from(side(shift)).unwrap_or(0);
        Destination {
            logical: (
                i32::try_from(side(48)).unwrap_or(0),
                i32::try_from(side(32)).unwrap_or(0),
            ),
            buffer: Size {
                w: small(16),
                h: small(0),
            },
        }
    }
}

/// The state shared by the UI thread and the render thread.
struct FrameRequests<S> {
    /// A tick is wanted but not requested yet.
    wanted: AtomicBool,
    /// The waiting destination, packed, or [`NO_DESTINATION`].
    destination: AtomicU64,
    background: AtomicBool,
    surface: S,
}

impl<S: FrameSurface> FrameRequests<S> {
    /// Whether a present now could block.
    fn may_wait(&self) -> bool {
        self.background.load(Ordering::Acquire) && !self.surface.is_shown()
    }

    /// Clears the wish for a tick and returns whether there was one.
    fn take_wanted(&self) -> bool {
        self.wanted.swap(false, Ordering::AcqRel)
    }

    /// Sends the waiting destination if it belongs to a buffer of `size`, and returns it. A newer
    /// one that arrives meanwhile keeps waiting.
    fn send_destination(&self, size: Size) -> Option<Destination> {
        let packed = self.destination.load(Ordering::Acquire);
        if packed == NO_DESTINATION {
            return None;
        }
        let destination = Destination::unpack(packed);
        if destination.buffer != size {
            return None;
        }
        let taken = self.destination.compare_exchange(
            packed,
            NO_DESTINATION,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        taken.ok()?;
        let (width, height) = destination.logical;
        self.surface.set_destination(width, height);
        Some(destination)
    }

    /// Makes `sent` wait again, unless there is a newer one.
    fn wait_again(&self, sent: Destination) {
        if let Some(packed) = sent.pack() {
            // Fails if a newer destination waits, which then wins.
            let _ = self.destination.compare_exchange(
                NO_DESTINATION,
                packed,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
    }

    /// Sends a wanted tick that no present took along.
    fn send_alone(&self) {
        if self.take_wanted() {
            self.surface.request_tick();
            self.surface.commit();
            self.surface.flush();
        }
    }
}

/// The UI thread's side.
pub(crate) struct FrameSource<S> {
    requests: Arc<FrameRequests<S>>,
    /// Created once, so asking for a tick does not allocate.
    send_alone: SurfaceCall,
}

impl<S: FrameSurface> FrameSource<S> {
    pub(crate) fn new(surface: S) -> FrameSource<S> {
        let requests = Arc::new(FrameRequests {
            wanted: AtomicBool::new(false),
            destination: AtomicU64::new(NO_DESTINATION),
            background: AtomicBool::new(false),
            surface,
        });
        let shared = Arc::clone(&requests);
        FrameSource {
            requests,
            send_alone: Arc::new(move || shared.send_alone()),
        }
    }

    /// Wraps `inner`, created at `size`, so its presents carry the wanted tick and the destination.
    pub(crate) fn backend(
        &self,
        inner: Box<dyn RenderBackend>,
        size: Size,
    ) -> Box<dyn RenderBackend> {
        Box::new(FrameBackend {
            inner,
            requests: Arc::clone(&self.requests),
            size,
            shown: UNSET,
        })
    }

    /// Sets the viewport's destination together with the first present of a `buffer`-sized buffer.
    /// Replaces one that still waits. Ignores sides that are 0 or past `u16::MAX`.
    pub(crate) fn set_destination(&self, logical: (i32, i32), buffer: Size) {
        if let Some(packed) = (Destination { logical, buffer }).pack() {
            self.requests.destination.store(packed, Ordering::Release);
        }
    }

    /// Call it before the driver's own calls for the move, so its frame and purge see it.
    pub(crate) fn set_background(&self, background: bool) {
        self.requests
            .background
            .store(background, Ordering::Release);
    }

    /// Asks for one tick. Does not wait or allocate. Without a render thread no tick comes.
    pub(crate) fn ask(&self, core: &HostCore) {
        self.requests.wanted.store(true, Ordering::Release);
        core.surface_call(Arc::clone(&self.send_alone));
    }
}

/// Passes every method on, those with a default body too, which would otherwise hide the inner
/// backend's answer.
struct FrameBackend<S> {
    inner: Box<dyn RenderBackend>,
    requests: Arc<FrameRequests<S>>,
    /// The size of the backend's buffers.
    size: Size,
    /// The destination of the last frame that was presented.
    shown: (i32, i32),
}

impl<S: FrameSurface> FrameBackend<S> {
    /// Runs `call`, which may present, with the destination and the tick requested before it.
    ///
    /// If nothing was presented, the last destination is set again and the new one keeps waiting.
    /// The final flush matters because the driver flushes without waiting, and what did not fit
    /// would stay in the buffer.
    fn present<R>(&mut self, call: impl FnOnce(&mut dyn RenderBackend) -> R) -> R {
        let sent = self.requests.send_destination(self.size);
        let requested = self.requests.take_wanted();
        if requested {
            self.requests.surface.request_frame();
        } else {
            // If nothing is presented, this goes out with a later commit. Until then the surface
            // counts as not shown.
            self.requests.surface.request_shown();
        }
        let before = self.inner.presented_frames();
        let answer = call(self.inner.as_mut());
        let presented = self.inner.presented_frames() != before;
        if let Some(sent) = sent {
            if presented {
                self.shown = sent.logical;
            } else {
                self.requests
                    .surface
                    .set_destination(self.shown.0, self.shown.1);
                self.requests.wait_again(sent);
            }
        }
        if requested && !presented {
            self.requests.surface.commit();
        }
        self.requests.surface.flush();
        answer
    }

    /// Drops a frame whose present could block. Its uploads are kept for the next draw, because the
    /// app counts them as sent. Its scene is wiped.
    fn let_go(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        let FramePacket {
            mut scene, uploads, ..
        } = frame;
        scene.wipe();
        self.inner.purge(Purge {
            uploads,
            keep_last: true,
            off_screen: true,
            ..Purge::default()
        })?;
        Ok(FrameStats::default())
    }
}

impl<S: FrameSurface> Backend for FrameBackend<S> {
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        // Also on an error: a backend that goes on draws its next buffer at this size.
        self.size = size;
        self.inner.resize(size)
    }

    fn draw(&mut self, frame: FramePacket) -> Result<FrameStats, RenderError> {
        if self.requests.may_wait() {
            return self.let_go(frame);
        }
        self.present(|inner| inner.draw(frame))
    }

    fn draw_at(
        &mut self,
        frame: FramePacket,
        desired_present_ns: Option<u64>,
    ) -> Result<FrameStats, RenderError> {
        if self.requests.may_wait() {
            return self.let_go(frame);
        }
        self.present(|inner| inner.draw_at(frame, desired_present_ns))
    }

    fn purge(&mut self, purge: Purge) -> Result<(), RenderError> {
        if self.requests.background.load(Ordering::Acquire) {
            return self.inner.purge(Purge {
                off_screen: true,
                ..purge
            });
        }
        let presents = purge.presents;
        let answer = self.present(|inner| inner.purge(purge));
        if presents > 1 {
            // The callback requested above came with the first present. This one follows the last,
            // so a masked frame does not have to wait for it.
            self.requests.surface.request_shown();
            self.requests.surface.commit();
            self.requests.surface.flush();
        }
        answer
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
        if self.requests.may_wait() {
            // The window is drawn in full when it returns.
            return Ok(FrameStats::default());
        }
        self.present(|inner| inner.redraw())
    }

    fn presented_frames(&self) -> u64 {
        self.inner.presented_frames()
    }

    fn frame_report(&self) -> Option<FrameReport> {
        self.inner.frame_report()
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_replay_line(&mut self) -> Option<String> {
        self.inner.take_replay_line()
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_identity_line(&mut self) -> Option<String> {
        self.inner.take_identity_line()
    }

    #[cfg(any(test, feature = "lab"))]
    fn take_retention_line(&mut self) -> Option<String> {
        self.inner.take_retention_line()
    }
}

#[cfg(test)]
mod tests;
