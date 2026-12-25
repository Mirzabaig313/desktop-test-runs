//! The frame source over Wayland: `wl_surface.frame` callbacks, asked for on the render thread
//! and answered on the UI thread.
//!
//! Every callback shares one [`ObjectData`] ([`Ticks`]), and its `done` is a flag the event loop
//! takes: no event is queued for `Dispatch`. What is left on Rust's heap is `wayland-backend`'s
//! own, two blocks for each object it manages (the flag that says the object is alive, and the
//! box `libwayland-client` keeps as the proxy's user data): allocated on the render thread with
//! the request, freed on the UI thread when `done` destroys the callback. `libwayland-client`
//! allocates its proxy and the event in C beside them.

use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use wayland_backend::client::{Backend, ObjectData, ObjectId};
use wayland_backend::protocol::Message;
use wayland_client::protocol::wl_callback::WlCallback;
use wayland_client::protocol::wl_surface::{self, WlSurface};
use wayland_client::{Connection, Proxy};

use super::FrameSurface;

/// The ticks that came: the object data of every frame callback. At most one is owed at a time,
/// so one flag holds them.
#[derive(Debug, Default)]
pub(crate) struct Ticks {
    came: AtomicBool,
}

impl Ticks {
    /// Whether a tick came since the last call.
    pub(crate) fn take(&self) -> bool {
        self.came.swap(false, Ordering::Relaxed)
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
        None
    }

    fn destroyed(&self, _: ObjectId) {}
}

/// The window's `wl_surface` as the frame source's surface.
pub(crate) struct WaylandFrames {
    conn: Connection,
    surface: WlSurface,
    ticks: Arc<Ticks>,
    /// Wakes the event loop, which flushes what a flush here left and waits for room.
    unsent: Box<dyn Fn() + Send + Sync>,
}

impl WaylandFrames {
    /// The frames of `surface` on `conn`: each tick sets `ticks`, and `unsent` runs, on the
    /// render thread, when a flush did not send everything.
    pub(crate) fn new(
        conn: Connection,
        surface: WlSurface,
        ticks: Arc<Ticks>,
        unsent: impl Fn() + Send + Sync + 'static,
    ) -> WaylandFrames {
        WaylandFrames {
            conn,
            surface,
            ticks,
            unsent: Box::new(unsent),
        }
    }
}

impl FrameSurface for WaylandFrames {
    fn request_frame(&self) {
        let ticks = Arc::clone(&self.ticks);
        // Refused only for a destroyed surface or a closed connection: the window is gone then,
        // and no tick is of use.
        let _: Result<WlCallback, _> = self
            .surface
            .send_constructor(wl_surface::Request::Frame {}, ticks);
    }

    fn commit(&self) {
        self.surface.commit();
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
