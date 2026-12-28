//! The app's side of the plugin channel: its bridge and the delivery on the UI thread.

use std::rc::Rc;
use std::sync::Arc;

use super::App;
use crate::plugin::PluginBridge;

impl App {
    /// The app's plugin bridge. The host sets the native side on it and passes replies and events
    /// to it, from any thread. Dropping the app closes it.
    pub fn plugin_bridge(&self) -> PluginBridge {
        self.plugins.bridge.clone()
    }

    /// Runs the waiting reply callbacks, event listeners and [`ui_channel`](crate::ui_channel)
    /// values. Returns whether any of them ran. [`App::frame`] calls it first, and a host calls it
    /// when the bridge says that work is waiting.
    ///
    /// Replies run before events, each in arrival order, then the values in the order they were
    /// queued, then the effects. A value sent meanwhile waits for the next call. A value whose
    /// receiver's scope ended is dropped.
    ///
    /// If the host has set no native side ([`PluginBridge::set_native`]) by now, the calls held for
    /// one are answered `Missing`. Events dropped from a full inbox raise one `PluginEventsDropped`
    /// [warning](App::take_warnings).
    ///
    /// # Panics
    ///
    /// Raises the first panic again once everything has run: a callback's or listener's, else a
    /// value's (or a `spawn`'s `work`), else an effect's.
    pub fn deliver_plugin(&mut self) -> bool {
        let plugins = Rc::clone(&self.plugins);
        let ui_inbox = Rc::clone(&self.ui_inbox);
        let (mut delivered, values) = self.rt.enter(|| (plugins.deliver(), ui_inbox.deliver()));
        let pictures = self.images.deliver(&self.warnings);
        let ran = delivered.ran || values.ran || pictures;
        if let Some(panic) = values.panic {
            delivered.keep_panic(panic);
        }
        let ran = match delivered.panic {
            Some(panic) => Err(panic),
            None => Ok(ran),
        };
        self.finish_then_wipe(ran)
    }

    /// Whether [`App::deliver_plugin`] has work.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn plugin_work_pending(&self) -> bool {
        self.plugins.bridge.has_work() || self.ui_inbox.has_values() || self.images.has_deliveries()
    }

    /// Sets the hook that asks the host for an [`App::deliver_plugin`], replacing any earlier one.
    /// With no hook, values sent to a [`ui_channel`](crate::ui_channel) wait for the next
    /// [`App::deliver_plugin`] or [`App::frame`].
    ///
    /// The hook is called at most once per delivery: by the first send or finished picture decode
    /// since the last one, on that thread, or by this call when something already waits. It is
    /// called with no lock held and carries no value or count. It must return promptly, must not
    /// call into the `App`, and must arrange one [`App::deliver_plugin`] on the UI thread soon.
    ///
    /// A hook must not panic. If it does, the panic goes on to whatever called it. A value already
    /// queued stays queued, but only the next send asks for a wake again.
    ///
    /// A send that took the hook just before it was replaced or the app dropped may still call it
    /// once afterwards. The hook must therefore stay callable, and be safe to drop, on any thread
    /// until its last reference is gone.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.ui_inbox.set_wake(wake);
        self.images.wake_if_ready();
    }
}
