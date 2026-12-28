//! The window's requests and state between the app and a desktop host.

use super::App;
use crate::window_request::{WindowFrame, WindowRequest, window_queue};
#[cfg(doc)]
use crate::{Env, MAX_WINDOW_REQUESTS};

impl App {
    /// Takes the window requests queued since the last call, oldest first. At most
    /// [`MAX_WINDOW_REQUESTS`] are kept, and the oldest is dropped beyond that. A desktop host that
    /// draws the app's frame calls this after every call into the app, while the press that made a
    /// request is still held.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn take_window_requests(&mut self) -> Vec<WindowRequest> {
        self.rt.enter(|| window_queue().take())
    }

    /// Tells the app the window's state ([`Env::window_frame`]).
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_window_frame(&mut self, frame: WindowFrame) {
        self.write_if_changed(self.env.window_frame, frame);
    }
}
