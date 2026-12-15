//! `TestApp`'s fake native side.

use std::sync::Arc;

use framebind_core::plugin::TestNative;

use crate::app::TestApp;

impl TestApp {
    /// Installs a [`TestNative`] as the app's native side, with `set_answers` called on it
    /// first, and draws one frame so the answers are delivered. A call made from now on, by a
    /// handler say, is sent to it at once and answered by what `set_answers` set.
    ///
    /// It cannot answer a call the root's build made: the first frame, drawn at creation, has
    /// answered it `Missing` already. [`TestApp::with_native`] installs before that frame.
    pub fn install_native(&mut self, set_answers: impl FnOnce(&TestNative)) -> Arc<TestNative> {
        let native = TestNative::install_with(&mut self.app, set_answers);
        self.frame();
        native
    }
}
