//! The frame source over Wayland: `wl_surface.frame` callbacks, asked for on the render thread
//! and answered on the UI thread.
//!
//! Every callback shares one [`ObjectData`] ([`Ticks`], or [`Shown`] for a commit that brings no
//! tick), and its `done` is a flag the event loop takes and a count the render thread reads: no
//! event is queued for `Dispatch`. What is left on Rust's heap is `wayland-backend`'s
//! own, two blocks for each object it manages (the flag that says the object is alive, and the
//! box `libwayland-client` keeps as the proxy's user data): allocated on the render thread with
//! the request, freed on the UI thread when `done` destroys the callback. `libwayland-client`
//! allocates its proxy and the event in C beside them.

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

/// The ticks that came: the object data of every frame callback that is one. At most one is owed at
/// a time, so one flag holds them.
#[derive(Debug, Default)]
pub(crate) struct Ticks {
    came: AtomicBool,
    /// The callbacks asked for with a present that have not come, ticks or not.
    owed: AtomicU32,
}

impl Ticks {
    /// Whether a tick came since the last call.
    pub(crate) fn take(&self) -> bool {
        self.came.swap(false, Ordering::Relaxed)
    }

    /// One more callback is asked for.
    fn ask(&self) {
        self.owed.fetch_add(1, Ordering::AcqRel);
    }

    /// One of them came, or none is to come for it.
    fn settle(&self) {
        self.owed.fetch_sub(1, Ordering::AcqRel);
    }

    /// Whether every callback asked for with a present has come.
    fn is_settled(&self) -> bool {
        self.owed.load(Ordering::Acquire) == 0
    }
}

impl ObjectData for Ticks {
    /// `done`, the callback's one event. It runs inside `libwayland-client`'s C dispatcher, on
    /// the UI thread, so it only sets the flag: the tick itself runs in the event loop, inside
    /// the dispatch guard. Its time, ms on an undefined base, is not read: the frame clock is
    /// the host's own.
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

/// The object data of a callback that is no tick: it says only that its commit was shown.
struct Shown(Arc<Ticks>);

impl ObjectData for Shown {
    /// `done`, as [`Ticks`]' own.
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

/// The object data of a tick asked with no present: it says nothing of what was shown.
struct TickAlone(Arc<Ticks>);

impl ObjectData for TickAlone {
    /// `done`, as [`Ticks`]' own.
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

/// Waits until the compositor has read every request made on `conn`, at most `bound_ms`
/// milliseconds, or until the connection is lost: a server destroys what a client that hung up had
/// left to read (`wl_client_connection_data`). True when it has. The UI thread, at the close.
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
        // A full socket has room once the compositor reads, which the wait below also ends on.
        let flushed = conn.flush().is_ok();
        let Some(guard) = conn.prepare_read() else {
            // The render thread's driver read the answer into our queue.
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
        // An error or a hang-up is readable, and its read says so.
        if readable && guard.read().is_err_and(|error| !would_block(&error)) {
            return false;
        }
    }
    true
}

/// Whether another reader of the connection took what there was.
fn would_block(error: &WaylandError) -> bool {
    matches!(error, WaylandError::Io(error) if error.kind() == ErrorKind::WouldBlock)
}

/// The window's `wl_surface` as the frame source's surface.
pub(crate) struct WaylandFrames {
    conn: Connection,
    surface: WlSurface,
    ticks: Arc<Ticks>,
    shown: Arc<Shown>,
    alone: Arc<TickAlone>,
    /// The surface's viewport, without `wp_viewporter`: none.
    viewport: Option<WpViewport>,
    /// Wakes the event loop, which flushes what a flush here left and waits for room.
    unsent: Box<dyn Fn() + Send + Sync>,
}

impl WaylandFrames {
    /// The frames of `surface` and its `viewport` on `conn`: each tick sets `ticks`, and
    /// `unsent` runs, on the render thread, when a flush did not send everything.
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
    /// Asks for one callback with `data`. False when it was refused, only for a destroyed surface or
    /// a closed connection: the window is gone then, and no tick is of use.
    fn request(&self, data: Arc<dyn ObjectData>) -> bool {
        let made: Result<WlCallback, _> = self
            .surface
            .send_constructor(wl_surface::Request::Frame {}, data);
        made.is_ok()
    }

    /// [`WaylandFrames::request`] for a present, counted until it comes.
    fn request_counted(&self, data: Arc<dyn ObjectData>) {
        // Before the request, so its answer finds it counted.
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
        // A full socket and a lost connection are both the event loop's: its next flush waits
        // for room, or ends the window.
        if self.conn.flush().is_err() {
            (self.unsent)();
        }
    }
}

#[cfg(test)]
mod tests;
