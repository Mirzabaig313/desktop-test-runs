//! `TestApp`'s fake native side.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use framebind_core::plugin::{NativeSide, Outgoing, TestNative};

use crate::app::TestApp;

/// The most deliveries [`TestApp::deliver_plugins`] makes before it gives up.
const MAX_PLUGIN_DELIVERIES: u32 = 32;

/// What `install_announcing_native` panics with when the app sent its native side something as
/// it was installed.
const NOT_QUIET: &str = "install_announcing_native needs an app with no held call and no listener";

/// What `deliver_plugins` panics with when work still waits after `MAX_PLUGIN_DELIVERIES`.
const STILL_WAITING: &str = "deliveries still waiting after 32 of them";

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

    /// [`install_native`](Self::install_native) behind a native side that sends `()` on the
    /// returned receiver for each message it hands to the [`TestNative`], after the
    /// `TestNative` recorded it (and answered it, when `set_answers` set an answer). A test on
    /// another thread waits on the receiver, with `recv_timeout` as a hang guard, to know a
    /// call was handed over without polling. A send to a receiver the test dropped is ignored.
    ///
    /// # Panics
    ///
    /// With "install_announcing_native needs an app with no held call and no listener", when
    /// the app sent anything to the `TestNative` as it was installed, which a held call or a
    /// listening root does: those would reach it twice. Install it on an app no call was
    /// made in and no channel is listened on, such as [`TestApp::bare`]'s.
    pub fn install_announcing_native(
        &mut self,
        set_answers: impl FnOnce(&TestNative),
    ) -> (Arc<TestNative>, Receiver<()>) {
        let (sent, announced) = mpsc::channel();
        let (native, at_install) = self.install_announcing(set_answers, sent, ());
        assert!(at_install.is_empty(), "{NOT_QUIET}");
        (native, announced)
    }

    /// Installs a [`TestNative`] with `set_answers`, then puts it behind a native side that
    /// sends `value` on `sent` for each message, after the `TestNative` recorded it, and draws
    /// one frame. Returns the `TestNative` and what it recorded at its own install (the held
    /// calls and the `Listen`s of a listening root), which the replace sends it again.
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
        // Replaces the bare `TestNative`: a call pending on it ends `HostGone`.
        self.app
            .plugin_bridge()
            .set_native(Arc::new(announcing) as Arc<dyn NativeSide>);
        self.frame();
        (native, at_install)
    }

    /// Calls `App::deliver_plugin` until it says nothing ran: the waiting reply callbacks, event
    /// listeners and `ui_channel` values have run, those queued by a callback included.
    ///
    /// It makes at most 32 deliveries: after the 32nd it only asks whether work waits
    /// (`App::plugin_work_pending`), and runs none.
    ///
    /// # Panics
    ///
    /// With "deliveries still waiting after 32 of them", when work still waits after 32
    /// deliveries: every test that delivers proves the queue drains.
    pub fn deliver_plugins(&mut self) {
        for _ in 0..MAX_PLUGIN_DELIVERIES {
            if !self.app.deliver_plugin() {
                return;
            }
        }
        assert!(!self.app.plugin_work_pending(), "{STILL_WAITING}");
    }
}

/// A native side that hands each message to a `TestNative`, which records it, then sends
/// `value` to the test.
struct Announcing<T> {
    native: Arc<TestNative>,
    sent: Sender<T>,
    value: T,
}

impl<T: Clone + Send + Sync> NativeSide for Announcing<T> {
    fn send(&self, message: Outgoing) {
        self.native.send(message);
        // The test may be gone: nothing is left to tell.
        let _ = self.sent.send(self.value.clone());
    }
}
