//! A fake native side for plugin crates' and apps' tests. Always compiled, so a plugin crate's
//! own tests can use it without a feature.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use super::bridge::{NativeSide, Outgoing, PluginError, WeakBridge};
use crate::App;

/// How [`TestNative::answer`] answers a channel's calls.
type Answer = Arc<dyn Fn(u32, &[u8]) -> Result<Vec<u8>, PluginError> + Send + Sync>;

/// A fake native side: records what Rust sent and lets the test answer.
///
/// It holds the bridge weakly, so installing it makes no cycle.
pub struct TestNative {
    sent: Mutex<Vec<Outgoing>>,
    answers: Mutex<HashMap<&'static str, Answer>>,
    bridge: WeakBridge,
}

/// The name alone: what was sent holds payloads.
impl fmt::Debug for TestNative {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TestNative").finish_non_exhaustive()
    }
}

impl TestNative {
    /// Makes one and sets it as the native side of `app`'s bridge.
    ///
    /// Calls made while the app's root was built (in [`App::new`]) were held for a native
    /// side, and are sent here, at install, before any [`answer`](Self::answer) can be set:
    /// they are recorded but not answered. To answer them, install with
    /// [`install_with`](Self::install_with) instead, or [`take`](Self::take) them and answer
    /// each with `app.plugin_bridge().reply(id, …)`; the next frame or `App::deliver_plugin`
    /// delivers it.
    pub fn install(app: &mut App) -> Arc<TestNative> {
        TestNative::install_with(app, |_| {})
    }

    /// [`install`](Self::install), with `set_answers` called on it first, so the
    /// [`answer`](Self::answer)s it sets answer the calls held from the root's build as they
    /// are sent at install. The next frame or `App::deliver_plugin` delivers those answers.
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

    /// What was sent since the last take, oldest first. The messages are the caller's now: a
    /// sensitive `Call` wipes its payload when it drops.
    pub fn take(&self) -> Vec<Outgoing> {
        std::mem::take(&mut *self.sent.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Answers every later `Call` on `channel` at once with `f(method, payload)`, through
    /// [`PluginBridge::reply`](super::PluginBridge::reply) as a real native side would (so a UI
    /// callback still waits for `App::deliver_plugin`). Answered calls are recorded too.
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
                // No lock held while the test's function runs.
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
