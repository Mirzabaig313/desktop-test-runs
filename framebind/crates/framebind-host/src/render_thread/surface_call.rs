//! The surface call: how a platform host reaches its window's surface while a render thread
//! draws into it.
//!
//! Some platforms let one thread at a time change a surface: on Wayland, the driver's present
//! attaches a buffer and commits the `wl_surface` from the render thread, and a commit from
//! another thread in the middle of that can be a fatal protocol error. A host there hands what it
//! has to do with the surface to the render thread, which does it between its frames. Android
//! and Apple hand over no call.

use std::sync::Arc;

use crate::host::HostCore;

/// What a host does with its window's surface on the render thread. It runs while no lock of
/// the render thread is held, and its last reference can drop on either thread.
pub type SurfaceCall = Arc<dyn Fn() + Send + Sync>;

impl HostCore {
    /// Hands `call` to the render thread, which runs it once, after the packet handed over
    /// before it (`RenderThread::surface_call`). Nothing happens without a renderer. The caller
    /// never waits for it, and it touches no heap.
    pub fn surface_call(&self, call: SurfaceCall) {
        if let Some(render) = &self.render {
            render.surface_call(call);
        }
    }
}
