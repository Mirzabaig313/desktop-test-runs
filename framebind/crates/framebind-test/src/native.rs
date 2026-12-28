use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use framebind_core::plugin::{NativeSide, Outgoing, TestNative};

use crate::app::TestApp;

/// The most deliveries of [`TestApp::deliver_plugins`]. `STILL_WAITING` names it.
const MAX_PLUGIN_DELIVERIES: u32 = 32;

const NOT_QUIET: &str = "install_announcing_native needs an app with no held call and no listener";

const STILL_WAITING: &str = "deliveries still waiting after 32 of them";

impl TestApp {
    /// Installs a [`TestNative`] as the app's native side, after `set_answers` ran on it, and draws
    /// one frame. It answers every call made from now on.
    ///
    /// For a call that the root's build makes, use [`TestApp::with_native`]: the first frame has
    /// already answered it with `Missing`.
    pub fn install_native(&mut self, set_answers: impl FnOnce(&TestNative)) -> Arc<TestNative> {
        let native = TestNative::install_with(&mut self.app, set_answers);
        self.frame();
        native
    }

    /// As [`install_native`](Self::install_native), and the returned receiver gets a `()` for each
    /// message, after the [`TestNative`] recorded and answered it. A test that calls from another
    /// thread can wait on it, with `recv_timeout`, instead of polling.
    ///
    /// # Panics
    ///
    /// When the app has a call waiting for a native side or listens on a channel, because those
    /// messages would arrive twice. Use an app without either, such as [`TestApp::bare`].
    pub fn install_announcing_native(
        &mut self,
        set_answers: impl FnOnce(&TestNative),
    ) -> (Arc<TestNative>, Receiver<()>) {
        let (sent, announced) = mpsc::channel();
        let (native, at_install) = self.install_announcing(set_answers, sent, ());
        assert!(at_install.is_empty(), "{NOT_QUIET}");
        (native, announced)
    }

    /// Installs a [`TestNative`], then puts a native side in front of it that sends `value` on
    /// `sent` for each message. Returns what the `TestNative` recorded at its own install, which
    /// the second install sends again.
    pub(crate) fn install_announcing<T: Clone + Send + Sync + 'static>(
        &mut self,
        set_answers: impl FnOnce(&TestNative),
        sent: Sender<T>,
        value: T,
    ) -> (Arc<TestNative>, Vec<Outgoing>) {
        let native = TestNative::install_with(&mut self.app, set_answers);
        let at_install = native.take();
        let announcing = Announcing {
            native: Arc::clone(&native),
            sent,
            value,
        };
        // A call pending on the bare `TestNative` ends as `HostGone`.
        self.app.plugin_bridge().set_native(Arc::new(announcing));
        self.frame();
        (native, at_install)
    }

    /// Runs the waiting plugin work until none is left: reply callbacks, event listeners and
    /// `ui_channel` values, including those that a callback queues.
    ///
    /// # Panics
    ///
    /// When work still waits after 32 deliveries.
    pub fn deliver_plugins(&mut self) {
        for _ in 0..MAX_PLUGIN_DELIVERIES {
            if !self.app.deliver_plugin() {
                return;
            }
        }
        assert!(!self.app.plugin_work_pending(), "{STILL_WAITING}");
    }
}

/// Hands each message to a `TestNative`, then sends `value`.
struct Announcing<T> {
    native: Arc<TestNative>,
    sent: Sender<T>,
    value: T,
}

impl<T: Clone + Send + Sync> NativeSide for Announcing<T> {
    fn send(&self, message: Outgoing) {
        self.native.send(message);
        // The test may have dropped the receiver.
        let _ = self.sent.send(self.value.clone());
    }
}
