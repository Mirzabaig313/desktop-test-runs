//! A fake native side for the tests of plugin crates and apps.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use super::bridge::{NativeSide, Outgoing, PluginError, WeakBridge};
use crate::App;

type Answer = Arc<dyn Fn(u32, &[u8]) -> Result<Vec<u8>, PluginError> + Send + Sync>;

/// A fake native side that records what Rust sent and can answer calls.
pub struct TestNative {
    sent: Mutex<Vec<Outgoing>>,
    answers: Mutex<HashMap<&'static str, Answer>>,
    bridge: WeakBridge,
}

/// Leaves out what was sent, which holds payloads.
impl fmt::Debug for TestNative {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestNative").finish_non_exhaustive()
    }
}

impl TestNative {
    /// Makes one and sets it as the native side of `app`.
    ///
    /// Calls that the app made while its root was built are sent now, before any
    /// [`answer`](Self::answer) can be set, and stay unanswered. Use
    /// [`install_with`](Self::install_with) to answer them.
    pub fn install(app: &mut App) -> Arc<TestNative> {
        TestNative::install_with(app, |_| {})
    }

    /// Like [`install`](Self::install), but calls `set_answers` first, so that its
    /// [`answer`](Self::answer)s also apply to the calls made while the root was built. The next
    /// frame or `App::deliver_plugin` delivers the replies.
    pub fn install_with(app: &mut App, set_answers: impl FnOnce(&TestNative)) -> Arc<TestNative> {
        let bridge = app.plugin_bridge();
        let native = Arc::new(TestNative {
            sent: Mutex::default(),
            answers: Mutex::default(),
            bridge: bridge.downgrade(),
        });
        set_answers(&native);
        bridge.set_native(Arc::clone(&native) as Arc<dyn NativeSide>);
        native
    }

    /// Takes what was sent since the last call, oldest first.
    pub fn take(&self) -> Vec<Outgoing> {
        std::mem::take(&mut *self.sent.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Answers every later `Call` on `channel` with `f(method, payload)`. As with a real native
    /// side, a UI callback runs at the next `App::deliver_plugin`. The calls are recorded too.
    pub fn answer(
        &self,
        channel: &'static str,
        f: impl Fn(u32, &[u8]) -> Result<Vec<u8>, PluginError> + Send + Sync + 'static,
    ) {
        self.answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(channel, Arc::new(f));
    }
}

impl NativeSide for TestNative {
    fn send(&self, message: Outgoing) {
        let reply = match &message {
            Outgoing::Call {
                id,
                channel,
                method,
                payload,
                ..
            } => {
                let answer = self
                    .answers
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get(channel)
                    .cloned();
                // `f` is the test's code and runs without the lock.
                answer.map(|f| (*id, f(*method, payload)))
            }
            _ => None,
        };
        self.sent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message);
        if let Some((id, result)) = reply
            && let Some(bridge) = self.bridge.upgrade()
        {
            bridge.reply(id, result);
        }
    }
}
