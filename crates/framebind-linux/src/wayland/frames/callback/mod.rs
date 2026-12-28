//! Frame callbacks: requested on the render thread, answered on the UI thread.
//!
//! A `done` sets a flag for the event loop and counts for the render thread. No event is queued.

use std::io::ErrorKind;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::time::Timespec;
use wayland_backend::client::{Backend, ObjectData, ObjectId, WaylandError};
use wayland_backend::protocol::Message;
use wayland_client::protocol::wl_callback::WlCallback;
use wayland_client::protocol::wl_display;
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Proxy};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;

use super::FrameSurface;
use crate::event_loop::boot_ms;

/// At most one tick is requested at a time, so a flag is enough.
#[derive(Debug, Default)]
pub(crate) struct Ticks {
    came: AtomicBool,
    /// Callbacks requested with a present that have not come yet, whether ticks or not.
    owed: AtomicU32,
}

impl Ticks {
    /// Whether a tick came since the last call.
    pub(crate) fn take(&self) -> bool {
        self.came.swap(false, Ordering::Relaxed)
    }

    fn ask(&self) {
        self.owed.fetch_add(1, Ordering::AcqRel);
    }

    /// A counted callback came or will never come.
    fn settle(&self) {
        self.owed.fetch_sub(1, Ordering::AcqRel);
    }

    /// Whether every counted callback has come.
    fn is_settled(&self) -> bool {
        self.owed.load(Ordering::Acquire) == 0
    }
}

impl ObjectData for Ticks {
    /// Handles `done`. Runs inside libwayland's C dispatcher, so it only sets the flag, and the
    /// loop runs the tick inside the panic guard. The event's time is ignored: its base is
    /// undefined.
    fn event(
        self: Arc<Self>,
        _: &Backend,
        _: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        self.came.store(true, Ordering::Relaxed);
        self.settle();
        None
    }

    fn destroyed(&self, _: ObjectId) {}
}

/// For a callback that only tells that its commit was shown.
struct Shown(Arc<Ticks>);

impl ObjectData for Shown {
    fn event(
        self: Arc<Self>,
        _: &Backend,
        _: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        self.0.settle();
        None
    }

    fn destroyed(&self, _: ObjectId) {}
}

/// For a tick without a present, which tells nothing about what was shown.
struct TickAlone(Arc<Ticks>);

impl ObjectData for TickAlone {
    fn event(
        self: Arc<Self>,
        _: &Backend,
        _: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData>> {
        self.0.came.store(true, Ordering::Relaxed);
        None
    }

    fn destroyed(&self, _: ObjectId) {}
}

/// Waits at most `bound_ms` until the compositor has read every request on `conn`. Returns whether
/// it has. Without this, a server may drop what a closed connection left unread.
pub(crate) fn wait_for_compositor(conn: &Connection, bound_ms: u32) -> bool {
    let answered = Arc::new(Ticks::default());
    let data = Arc::clone(&answered) as Arc<dyn ObjectData>;
    answered.ask();
    let asked: Result<WlCallback, _> = conn
        .display()
        .send_constructor(wl_display::Request::Sync {}, data);
    if asked.is_err() {
        return false;
    }
    let deadline_ms = boot_ms().saturating_add(i64::from(bound_ms));
    while !answered.take() {
        let left_ms = deadline_ms.saturating_sub(boot_ms());
        if left_ms <= 0 {
            return false;
        }
        // If the socket was full, the wait below also ends when there is room.
        let flushed = conn.flush().is_ok();
        let Some(guard) = conn.prepare_read() else {
            // The Vulkan driver, which reads the same connection, put events into our queue.
            if conn.backend().dispatch_inner_queue().is_err() {
                return false;
            }
            continue;
        };
        let events = if flushed {
            PollFlags::IN
        } else {
            PollFlags::IN | PollFlags::OUT
        };
        let timeout = Timespec {
            tv_sec: left_ms / 1_000,
            tv_nsec: left_ms % 1_000 * 1_000_000,
        };
        let display = guard.connection_fd();
        let readable = {
            let mut fds = [PollFd::new(&display, events)];
            let polled = poll(&mut fds, Some(&timeout));
            polled.is_ok() && !fds[0].revents().difference(PollFlags::OUT).is_empty()
        };
        // An error or hang-up counts as readable, and the read reports it.
        if readable && guard.read().is_err_and(|error| !would_block(&error)) {
            return false;
        }
    }
    true
}

/// Another reader of the connection may have taken the data.
fn would_block(error: &WaylandError) -> bool {
    matches!(error, WaylandError::Io(error) if error.kind() == ErrorKind::WouldBlock)
}

pub(crate) struct WaylandFrames {
    conn: Connection,
    surface: WlSurface,
    ticks: Arc<Ticks>,
    shown: Arc<Shown>,
    alone: Arc<TickAlone>,
    /// `None` without `wp_viewporter`.
    viewport: Option<WpViewport>,
    /// Wakes the event loop to send what a flush here could not.
    unsent: Box<dyn Fn() + Send + Sync>,
}

impl WaylandFrames {
    /// `unsent` runs on the render thread when a flush did not send everything.
    pub(crate) fn new(
        conn: Connection,
        surface: WlSurface,
        viewport: Option<WpViewport>,
        ticks: Arc<Ticks>,
        unsent: impl Fn() + Send + Sync + 'static,
    ) -> WaylandFrames {
        WaylandFrames {
            conn,
            surface,
            shown: Arc::new(Shown(Arc::clone(&ticks))),
            alone: Arc::new(TickAlone(Arc::clone(&ticks))),
            ticks,
            viewport,
            unsent: Box::new(unsent),
        }
    }
}

impl WaylandFrames {
    /// Requests a callback. False if the surface or the connection is gone.
    fn request(&self, data: Arc<dyn ObjectData>) -> bool {
        let made: Result<WlCallback, _> = self
            .surface
            .send_constructor(wl_surface::Request::Frame {}, data);
        made.is_ok()
    }

    /// Like [`WaylandFrames::request`], but counted until the callback comes.
    fn request_counted(&self, data: Arc<dyn ObjectData>) {
        // Counted first, because the answer can come at once.
        self.ticks.ask();
        if !self.request(data) {
            self.ticks.settle();
        }
    }
}

impl FrameSurface for WaylandFrames {
    fn request_frame(&self) {
        self.request_counted(Arc::clone(&self.ticks) as Arc<dyn ObjectData>);
    }

    fn request_tick(&self) {
        self.request(Arc::clone(&self.alone) as Arc<dyn ObjectData>);
    }

    fn request_shown(&self) {
        self.request_counted(Arc::clone(&self.shown) as Arc<dyn ObjectData>);
    }

    fn is_shown(&self) -> bool {
        self.ticks.is_settled()
    }

    fn commit(&self) {
        self.surface.commit();
    }

    fn set_destination(&self, width: i32, height: i32) {
        // The viewport is destroyed only after the render thread is joined.
        if let Some(viewport) = &self.viewport {
            viewport.set_destination(width, height);
        }
    }

    fn flush(&self) {
        // The event loop handles both a full socket and a lost connection.
        if self.conn.flush().is_err() {
            (self.unsent)();
        }
    }
}

#[cfg(test)]
mod tests;
