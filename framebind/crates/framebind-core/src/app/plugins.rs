//! The app's side of the plugin channel: its bridge, and the delivery of what waits for the UI
//! thread.

use std::rc::Rc;
use std::sync::Arc;

use super::App;
use crate::plugin::PluginBridge;

impl App {
    /// The app's plugin bridge, for the host to set the native side on and to pass replies
    /// and events to, from any thread. Dropping the app closes it.
    pub fn plugin_bridge(&self) -> PluginBridge {
        self.plugins.bridge.clone()
    }

    /// Runs waiting reply callbacks and event listeners, then the values waiting for a
    /// [`ui_channel`](crate::ui_channel) receiver. Returns whether any of them ran.
    ///
    /// Callbacks run in arrival order, replies before events, then the values in the order
    /// they were queued (one sender's in send order), then effects run once as after
    /// [`App::update`], so what a value's `on_value` changed (a focus request included) is
    /// applied in this call. A value sent meanwhile, by an `on_value` too, waits for the next
    /// call. A value whose receiver's scope ended drops here, unrun.
    ///
    /// While the host has never set a native side ([`PluginBridge::set_native`]), the calls
    /// held for one are answered `Missing` here, so an app with no native side at all sees
    /// `Missing` on its first delivery (or frame). A host calls this when the bridge tells it
    /// work is waiting ([`App::plugin_work_pending`]); [`App::frame`] calls it first too.
    /// Events dropped from a full inbox raise one `PluginEventsDropped`
    /// [warning](App::take_warnings).
    ///
    /// # Panics
    ///
    /// Re-raises the first panic in the order things ran, after every callback, listener and
    /// value ran and effects were flushed: a reply callback's or listener's, else a value's
    /// `on_value` (or a `spawn`'s `work`), else an effect's in the flush. The others' payloads
    /// are dropped.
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
        let ran = self.flush_then_finish(ran);
        self.wipe_if_asked();
        ran
    }

    /// Whether [`App::deliver_plugin`] has work: a plugin reply or event, or a value for a
    /// [`ui_channel`](crate::ui_channel) receiver.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn plugin_work_pending(&self) -> bool {
        self.plugins.bridge.has_work() || self.ui_inbox.has_values() || self.images.has_deliveries()
    }

    /// UI thread: sets the host's wake hook, replacing any earlier one. A host sets it so that a
    /// value sent to a [`ui_channel`](crate::ui_channel) receiver from any thread while the
    /// app is at rest gets a delivery; with no hook, values wait for the next
    /// [`App::deliver_plugin`] or [`App::frame`] (tests, `TestNative`, a host that sets none).
    ///
    /// The hook is called on the sending thread, never under a framework lock, at most once
    /// per delivery cycle: by the first send since the last delivery that queued a value or was
    /// refused as full (a delivery makes room), by the first picture decode job that ends since
    /// the last delivery (on its `framebind-image` thread), and by this call at once when
    /// values or decoded pictures already wait (one sent while the root view was built). It
    /// carries nothing: no value, no count.
    /// It must return promptly, must not call into the `App`, and must arrange one
    /// [`App::deliver_plugin`] on the UI thread soon. It may use a channel's senders (it holds
    /// no lock of the channel's).
    ///
    /// A hook must not panic. If it does, the panic goes on to whatever called it: the send
    /// that called it, on the sender's thread, or this `set_wake`, on the UI thread. A value
    /// that send queued stays queued, and no wake is asked for it: it waits for the next send
    /// (which calls the hook again), [`App::deliver_plugin`] or [`App::frame`]. A value that
    /// send was refused (`Full`) is dropped on the sender's thread with the unwind.
    ///
    /// The app's drop and the next `set_wake` release the framework's reference to the hook,
    /// on the UI thread. A send takes its own reference under the channel's lock and calls the
    /// hook after letting go of it, so a send that took the hook just before the drop or the
    /// replacement may still call it once afterwards, on its own thread, and then releases
    /// that reference there, possibly the last. So a hook must stay callable, and be safe to
    /// drop, on any thread until its last reference is gone.
    ///
    /// For Framebind's own hosts, [outside the version promise](crate#what-is-promised).
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.ui_inbox.set_wake(wake);
        self.images.wake_if_ready();
    }
}
