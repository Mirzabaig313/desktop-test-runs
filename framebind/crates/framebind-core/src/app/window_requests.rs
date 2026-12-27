//! The window's requests and state between the app and a desktop host: the pull of the
//! requests the header bar queued, and the setter of [`Env::window_frame`].

use super::App;
use crate::window_request::{WindowFrame, WindowRequest, window_queue};
// Named only by the doc links.
#[cfg(doc)]
use crate::{Env, MAX_WINDOW_REQUESTS};

impl App {
    /// The window requests queued since the last call, oldest first: at most
    /// [`MAX_WINDOW_REQUESTS`], the oldest dropped beyond. A desktop host that draws the app's
    /// frame takes them after every call into the app, while the press that made one is still
    /// held; no phone host calls it. With nothing queued it makes no heap operation.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_window_requests(&mut self) -> Vec<WindowRequest> {
        self.rt.enter(|| window_queue().take())
    }

    /// Tells the app the window's state ([`Env::window_frame`]). Only a change writes the
    /// signal.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_window_frame(&mut self, frame: WindowFrame) {
        let env = self.env;
        self.rt.enter(|| {
            if env.window_frame.get_untracked() != frame {
                env.window_frame.set(frame);
            }
        });
        self.flush_then_wipe();
    }
}
