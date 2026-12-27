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
//! **The viewport's destination.** A new logical size for the window's `wp_viewport`
//! ([`FrameSource::set_destination`], UI thread) names the buffer size it belongs to, and waits
//! for the first present whose buffer has that size (the backend's size, which its creation and
//! each `resize` set): that present sends it just before the backend's own requests, so the
//! buffer and the size it maps to apply at one commit. A present still drawing the old size
//! sends nothing, and a tick asked alone carries none. A present that presents nothing has sent
//! it already, so it sends the destination before it again (or unsets it, before the first)
//! and keeps the new one waiting: the commit that carries the tick then shows the old buffer at
//! its old size. With a destination and no source rectangle `wp_viewport` scales any buffer to
//! it, so a mismatch would be a frame drawn stretched, never a protocol error.
//!
//! The module is built on every target, with the surface behind [`FrameSurface`], so its tests
//! run on the build machine; `callback` is the Wayland half.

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
pub(crate) use callback::{Ticks, WaylandFrames};

/// What the frame source does with the window's surface. Called on the render thread only.
pub(crate) trait FrameSurface: Send + Sync + 'static {
    /// Asks for one tick, which applies at the surface's next commit.
    fn request_frame(&self);
    /// Commits the surface's pending state, with no buffer attached.
    fn commit(&self);
    /// Sends the requests that wait in the connection's buffer, without waiting for room.
    fn flush(&self);
    /// Sets the viewport's destination, the surface's size in logical units, which applies at
    /// the surface's next commit.
    fn set_destination(&self, width: i32, height: i32);
}

/// The destination that unsets the viewport's: the protocol's -1 by -1.
const UNSET: (i32, i32) = (-1, -1);

/// No destination waits to be sent.
const NO_DESTINATION: u64 = 0;

/// A viewport destination and the buffer size it maps, each side from 1 to `u16::MAX`, so the
/// two fit one atomic: a buffer side is at most `MAX_SURFACE_SIDE_PX` (16,384), and a logical
/// side past 65,535 would need a scale under 0.25, which the host refuses.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Destination {
    /// The surface's size in logical units.
    logical: (i32, i32),
    /// The size in physical pixels of the buffer it belongs to.
    buffer: Size,
}

impl Destination {
    /// The four sides, 16 bits each, never [`NO_DESTINATION`]; `None` for a side out of range.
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

    /// The destination [`Destination::pack`] gave `packed`.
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

/// The surface and the one tick wanted of it, shared by the UI and the render thread.
struct FrameRequests<S> {
    /// A tick is wanted and not asked of the compositor: at most one, as the driver asks for
    /// the next only after the last came.
    wanted: AtomicBool,
    /// The destination that waits for a present of its buffer size, packed
    /// ([`Destination::pack`]); [`NO_DESTINATION`] when none waits.
    destination: AtomicU64,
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

    /// Sends the waiting destination when it belongs to a buffer of `size`, and returns it. A
    /// newer one that comes meanwhile stays waiting for the next present.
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

    /// Puts `sent` back to wait, unless a newer one came meanwhile.
    fn wait_again(&self, sent: Destination) {
        if let Some(packed) = sent.pack() {
            // A newer destination has the slot: it wins, so a refusal here is the answer.
            let _ = self.destination.compare_exchange(
                NO_DESTINATION,
                packed,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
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
            destination: AtomicU64::new(NO_DESTINATION),
            surface,
        });
        let shared = Arc::clone(&requests);
        FrameSource {
            requests,
            send_alone: Arc::new(move || shared.send_alone()),
        }
    }

    /// `inner`, made at `size`, with every present carrying the tick wanted at its time and the
    /// destination of its buffer size.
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

    /// Sets the viewport's destination to `logical` with the first present of a buffer of
    /// `buffer` physical pixels; a later one before it replaces it. A side below 1 or above
    /// `u16::MAX` sets nothing (the protocol refuses a logical side below 1). No heap
    /// operation.
    pub(crate) fn set_destination(&self, logical: (i32, i32), buffer: Size) {
        if let Some(packed) = (Destination { logical, buffer }).pack() {
            self.requests.destination.store(packed, Ordering::Release);
        }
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
    /// The size of the backend's buffers: its creation's, then each `resize`'s.
    size: Size,
    /// The destination of the last present that showed a frame, [`UNSET`] before any.
    shown: (i32, i32),
}

impl<S: FrameSurface> FrameBackend<S> {
    /// Runs `call`, which may present, with the destination of this buffer size and the wanted
    /// tick asked for before it. When nothing was presented, the destination sent goes back to
    /// wait and the one shown is set again (module docs). Every present ends with a flush: the
    /// driver flushes without waiting, so what did not fit in the socket would otherwise wait
    /// for a request that does not come.
    fn present<R>(&mut self, call: impl FnOnce(&mut dyn RenderBackend) -> R) -> R {
        let sent = self.requests.send_destination(self.size);
        let requested = self.requests.request_wanted();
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
}

impl<S: FrameSurface> Backend for FrameBackend<S> {
    fn resize(&mut self, size: Size) -> Result<(), RenderError> {
        // Even on an error: a backend that goes on draws its next buffer at this size.
        self.size = size;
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
