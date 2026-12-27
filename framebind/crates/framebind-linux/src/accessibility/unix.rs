//! AccessKit's AT-SPI adapter (`accesskit_unix` 0.24.1) behind [`AdapterHandle`].
//!
//! Read in its source (`context.rs`, `adapter.rs`): the first `Adapter::new` of the process
//! starts one thread (`thread::spawn`, unnamed) that opens its own session-bus connection and runs
//! a private `async-executor`, and every adapter after it talks to that thread over a channel
//! whose sender is a process-wide static. The thread has no end but the process's, or no session
//! bus at its start; an unrecoverable `zbus` error panics on it, which unwinds that thread only
//! (the workspace does not abort on panic) and ends screen reader support. It cannot run on the
//! host's `framebind-dbus` thread: the executor and the connection are the crate's own. So the
//! host makes an adapter only while a screen reader is on (D-DESKTOP-10). At rest the thread waits
//! on its connection and wakes nothing.

use std::sync::Arc;

use accesskit::TreeUpdate;

use super::{AdapterHandle, Handlers, Signals};

/// AccessKit's adapter.
pub(crate) struct UnixAdapter(accesskit_unix::Adapter);

impl AdapterHandle for UnixAdapter {
    fn update_if_active(&mut self, tree: TreeUpdate) {
        self.0.update_if_active(|| tree);
    }

    fn focus(&mut self, focused: bool) {
        self.0.update_window_focus_state(focused);
    }
}

/// An adapter whose three handlers report to `signals`.
pub(crate) fn make(signals: &Arc<Signals>) -> UnixAdapter {
    UnixAdapter(accesskit_unix::Adapter::new(
        Handlers(Arc::clone(signals)),
        Handlers(Arc::clone(signals)),
        Handlers(Arc::clone(signals)),
    ))
}
