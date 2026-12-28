//! Lets a host work on its window's surface from the render thread.
//!
//! On Wayland the driver's present attaches a buffer and commits the `wl_surface` from the render
//! thread, and a commit from another thread in between can be a fatal protocol error. A host there
//! passes its work to the render thread, which runs it between frames.

use std::sync::Arc;

use crate::host::HostCore;

/// Work on the window's surface. It runs with no lock of the render thread held. Its last reference
/// can drop on either thread.
pub type SurfaceCall = Arc<dyn Fn() + Send + Sync>;

impl HostCore {
    /// Runs `call` once on the render thread, after the packet handed over before it. Does nothing
    /// without a renderer. It never waits and does not allocate.
    pub fn surface_call(&self, call: SurfaceCall) {
        if let Some(render) = &self.render {
            render.surface_call(call);
        }
    }
}
