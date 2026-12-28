//! A plugin's channel and its front ends: callbacks and signals on the UI thread, and a blocking
//! handle for other threads.
//!
//! The callbacks live in [`PluginUi`], a runtime extension, and not in the bridge. They run with no
//! lock and no `RefCell` borrow held.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use super::blocking::BlockingChannel;
use super::bridge::{DEFAULT_MAX_MESSAGE, Event, PluginBridge, PluginError, wipe};
use super::payload::Payload;
use crate::reactive::{
    CallScopes, Scope, Signal, extension, lasting_owner, on_cleanup, owner_disposed, scope_below,
    signal,
};
use crate::unwind::{PanicPayload, keep_first_panic};
use crate::warnings::{PLUGIN_EVENTS_DROPPED, warn};

/// A plugin's channel. Declare it as a `const` in the plugin crate.
///
/// Make it with [`Channel::secret`] or [`Channel::plain`]. There is no other way, so an author
/// cannot forget the choice:
///
/// ```compile_fail,E0599
/// use framebind_core::plugin::Channel;
/// const VAULT: Channel = Channel::new("com.example.vault");
/// ```
///
/// The native half has to say the same (`Plugin.sensitive` in Kotlin).
#[derive(Clone, Copy, Debug)]
pub struct Channel {
    name: &'static str,
    sensitive: bool,
    max_message: usize,
}

impl Channel {
    /// A channel that carries no secret, named in reverse-DNS style such as `com.example.battery`,
    /// with a message limit of 1 MiB. Its payloads are **not wiped**. Use [`Channel::secret`] for a
    /// password, a key, a token, or the user's own text or files.
    pub const fn plain(name: &'static str) -> Channel {
        Channel::with_flag(name, false)
    }

    /// A channel that carries secrets, named in reverse-DNS style such as `com.example.vault`, with
    /// a message limit of 1 MiB. Each Rust buffer that held a payload is wiped after the delivery
    /// or when it drops.
    ///
    /// Declare a name only once. A call uses the flag and the limit of the `Channel` it is made
    /// with, and listeners on one name share a queue.
    pub const fn secret(name: &'static str) -> Channel {
        Channel::with_flag(name, true)
    }

    const fn with_flag(name: &'static str, sensitive: bool) -> Channel {
        Channel {
            name,
            sensitive,
            max_message: DEFAULT_MAX_MESSAGE,
        }
    }

    /// Sets the largest message in bytes, in both directions. A call or a reply over it fails with
    /// [`PluginError::TooLarge`], and an event over it is dropped.
    #[must_use]
    pub const fn max_message(self, bytes: usize) -> Channel {
        Channel {
            max_message: bytes,
            ..self
        }
    }

    /// The name that the native side is registered under.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Whether the channel carries secrets ([`Channel::secret`]).
    pub const fn is_sensitive(&self) -> bool {
        self.sensitive
    }

    /// The largest message in bytes ([`Channel::max_message`]).
    pub const fn message_limit(&self) -> usize {
        self.max_message
    }

    /// Calls `method` on the native side. `on_reply` runs once on the UI thread, in
    /// `App::deliver_plugin` and never inside `call`, also for a call that fails at once.
    ///
    /// The call belongs to the current scope. A call made in a handler belongs to the scope the
    /// handler was made in, so the next tap does not cancel it. When the scope ends first, the
    /// native side gets `Outgoing::Cancel` and `on_reply` never runs. `on_reply` runs inside the
    /// scope too, so the signals and effects it creates live as long as the scope does.
    ///
    /// A call made before the host set a native side, for example in the root view's build, is held
    /// and sent by the first [`set_native`](super::PluginBridge::set_native). It fails with
    /// `Missing` if a delivery comes first or more than [`MAX_HELD_CALLS`](super::MAX_HELD_CALLS)
    /// are held.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn call(
        &self,
        method: u32,
        payload: Vec<u8>,
        on_reply: impl FnOnce(Result<Payload, PluginError>) + 'static,
    ) -> CallHandle {
        if owner_disposed() {
            return self.never_made(payload);
        }
        self.start(lasting_owner(), method, payload, Box::new(on_reply))
    }

    /// For a scope that is already disposed. The call could never be cancelled, so none is made.
    fn never_made(&self, payload: Vec<u8>) -> CallHandle {
        let mut payload = payload;
        if self.sensitive {
            wipe(&mut payload);
        }
        CallHandle { id: None }
    }

    /// Sends a call that is cancelled when `owner` ends.
    fn start(
        &self,
        owner: Option<Scope>,
        method: u32,
        payload: Vec<u8>,
        on_reply: Box<dyn FnOnce(Result<Payload, PluginError>)>,
    ) -> CallHandle {
        let ui = plugin_ui();
        // The call has a scope of its own, which is freed at the delivery. Otherwise a long-lived
        // owner would collect a cleanup for every call.
        let scope = scope_below(owner);
        let (id, sent) = ui.bridge.call_ui(self, method, payload);
        ui.calls.borrow_mut().insert(
            id,
            PendingCall {
                owner,
                scope,
                on_reply,
            },
        );
        scope.run(|| on_cleanup(move || cancel(id, false)));
        // The callback is registered by now and will get the queued `HostGone`.
        if let Err(panic) = sent {
            std::panic::resume_unwind(panic);
        }
        CallHandle { id: Some(id) }
    }

    /// [`Channel::call`] into a signal, which is `None` until the result arrives.
    ///
    /// The signal and the call belong to the current scope. In a handler that is the scope of the
    /// handler's run. When it ends, a pending call is cancelled and the [`Payload`] is dropped.
    /// Reading with `get` clones the payload, and each clone of a secret is wiped too.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn call_signal(
        &self,
        method: u32,
        payload: Vec<u8>,
    ) -> Signal<Option<Result<Payload, PluginError>>> {
        let result = signal(None);
        if owner_disposed() {
            self.never_made(payload);
            return result;
        }
        let on_reply = move |r| {
            // The call ends with the signal's scope, so this should not fail.
            result.try_set(Some(r));
        };
        self.start(Scope::current(), method, payload, Box::new(on_reply));
        result
    }

    /// Runs `on_event` on the UI thread for each event, until the scope ends or
    /// [`ListenHandle::stop`] is called. The first listener on a channel sends the native side
    /// `Outgoing::Listen`, and the last one that leaves sends `Unlisten`.
    ///
    /// A listener made in a handler belongs to the scope the handler was made in. A handler that
    /// listens on every tap therefore adds one listener per tap. Each run of `on_event` gets a
    /// scope of its own, as a handler does.
    ///
    /// A listener hears only events that arrive after it was made and that are within its own
    /// channel's limit. The payload is wiped after the last listener, on a plain channel too.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn listen(&self, on_event: impl FnMut(u32, &[u8]) + 'static) -> ListenHandle {
        if owner_disposed() {
            return ListenHandle { scope: None };
        }
        let ui = plugin_ui();
        let owner = lasting_owner();
        let scope = scope_below(owner);
        let key = ui.next_listener.get();
        ui.next_listener.set(key + 1);
        // Runs belong to `owner` and not to `scope`. What a listener makes after it stopped itself
        // still lives.
        let run: Listener = Rc::new(RefCell::new((CallScopes::under(owner), Box::new(on_event))));
        // Each listener can raise the channel's limit, so the bridge is told about all of them.
        let from = ui.bridge.listen(self);
        ui.listeners
            .borrow_mut()
            .entry(self.name)
            .or_default()
            .push(ListenerEntry {
                key,
                from,
                limit: self.max_message,
                run,
            });
        let name = self.name;
        scope.run(|| on_cleanup(move || stop_listening(name, key)));
        ListenHandle { scope: Some(scope) }
    }

    /// A handle for calls from other threads. Make it on the UI thread.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn blocking(&self) -> BlockingChannel {
        BlockingChannel::new(plugin_ui().bridge.clone(), *self)
    }
}

/// A call made with [`Channel::call`]. Dropping the handle does not cancel it.
#[derive(Debug)]
pub struct CallHandle {
    /// `None` for a call that was never made.
    id: Option<u64>,
}

impl CallHandle {
    /// Cancels the call. The native side gets `Outgoing::Cancel`, and the callback never runs. Does
    /// nothing after the callback ran.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn cancel(self) {
        if let Some(id) = self.id {
            cancel(id, true);
        }
    }
}

/// A listener made with [`Channel::listen`]. Dropping the handle does not stop it.
#[derive(Debug)]
pub struct ListenHandle {
    /// The listener's own scope, whose cleanup stops it. `None` for a listener that was never made.
    scope: Option<Scope>,
}

impl ListenHandle {
    /// Stops the listener. It hears no more events, not even those that already wait for a
    /// delivery. Does nothing after its scope ended.
    ///
    /// It may be called inside the listener. That run then finishes, and what it made with
    /// [`Channel::call`] or [`Channel::listen`] lives on.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter), or inside another runtime than the one
    /// the listener was made in.
    pub fn stop(self) {
        if let Some(scope) = self.scope {
            scope.dispose();
        }
    }
}

struct PendingCall {
    /// The scope that the call belongs to and that `on_reply` runs in.
    owner: Option<Scope>,
    /// The call's own scope below `owner`. Its cleanup cancels the call.
    scope: Scope,
    on_reply: Box<dyn FnOnce(Result<Payload, PluginError>)>,
}

/// The scopes of a listener's runs, and its function.
type Listener = Rc<RefCell<(CallScopes, Box<dyn FnMut(u32, &[u8])>)>>;

#[derive(Clone)]
struct ListenerEntry {
    key: u64,
    /// The stamp of the first event it may hear.
    from: u64,
    /// Its own channel's limit.
    limit: usize,
    run: Listener,
}

/// The UI thread's side of the plugin channels, one per runtime. The `App` makes it first, because
/// the bridge takes the current thread for the UI thread.
pub(crate) struct PluginUi {
    pub(crate) bridge: PluginBridge,
    calls: RefCell<HashMap<u64, PendingCall>>,
    /// In the order they were made.
    listeners: RefCell<HashMap<&'static str, Vec<ListenerEntry>>>,
    next_listener: Cell<u64>,
}

impl Default for PluginUi {
    fn default() -> PluginUi {
        PluginUi {
            bridge: PluginBridge::new(),
            calls: RefCell::default(),
            listeners: RefCell::default(),
            next_listener: Cell::new(0),
        }
    }
}

pub(crate) fn plugin_ui() -> Rc<PluginUi> {
    extension::<PluginUi>()
}

/// Whether a delivery ran any callback, and the first panic of one.
pub(crate) struct Delivered {
    pub(crate) ran: bool,
    pub(crate) panic: Option<PanicPayload>,
}

impl Delivered {
    pub(crate) fn keep_panic(&mut self, panic: PanicPayload) {
        keep_first_panic(&mut self.panic, panic);
    }
}

impl PluginUi {
    /// Runs the waiting reply callbacks and then the event listeners, in arrival order. The rest
    /// still run after a panic, and the caller re-raises the first one after its flush. Must run
    /// inside the runtime.
    pub(crate) fn deliver(&self) -> Delivered {
        let inbox = self.bridge.take_inbox();
        if inbox.dropped_events > 0 {
            warn(PLUGIN_EVENTS_DROPPED, inbox.dropped_events);
        }
        let mut done = Delivered {
            ran: false,
            panic: None,
        };
        for reply in inbox.replies {
            let call = self.calls.borrow_mut().remove(&reply.id);
            // Cancelled before the delivery, possibly by an earlier callback of it.
            let Some(call) = call else { continue };
            // The call is removed, so its cleanup does nothing.
            call.scope.dispose();
            // Not reached: an owner's end cancels its calls.
            if call.owner.is_some_and(|owner| !owner.is_alive()) {
                continue;
            }
            let result = reply.result;
            let on_reply = call.on_reply;
            done.ran = true;
            let ran = catch_unwind(AssertUnwindSafe(|| match call.owner {
                Some(owner) => owner.run(|| on_reply(result)),
                None => on_reply(result),
            }));
            if let Err(panic) = ran {
                done.keep_panic(panic);
            }
        }
        for event in inbox.events {
            let listeners: Vec<ListenerEntry> = self
                .listeners
                .borrow()
                .get(event.channel)
                .cloned()
                .unwrap_or_default();
            for entry in listeners {
                self.hear(&entry, &event, &mut done);
                // The listener was stopped meanwhile. Dropping it runs the cleanups of its last
                // run, which can panic.
                if let Err(panic) = catch_unwind(AssertUnwindSafe(|| drop(entry))) {
                    done.keep_panic(panic);
                }
            }
        }
        done
    }

    /// Runs `entry`'s listener if the event is for it.
    fn hear(&self, entry: &ListenerEntry, event: &Event, done: &mut Delivered) {
        if event.stamp < entry.from || event.payload.len() > entry.limit {
            return;
        }
        // An earlier listener can have removed this one.
        if !self.is_listening(event.channel, entry.key) {
            return;
        }
        // Busy only when a listener itself runs a delivery.
        let Ok(mut listener) = entry.run.try_borrow_mut() else {
            return;
        };
        let (scopes, on_event) = &mut *listener;
        done.ran = true;
        let ran = catch_unwind(AssertUnwindSafe(|| {
            scopes.run(|| on_event(event.event, &event.payload));
        }));
        if let Err(panic) = ran {
            done.keep_panic(panic);
        }
    }

    /// On every channel.
    #[cfg(test)]
    pub(crate) fn listener_count(&self) -> usize {
        self.listeners.borrow().values().map(Vec::len).sum()
    }

    fn is_listening(&self, channel: &str, key: u64) -> bool {
        self.listeners
            .borrow()
            .get(channel)
            .is_some_and(|list| list.iter().any(|e| e.key == key))
    }
}

/// Cancels the UI call `id` if its callback has not run. `dispose` is false when called from the
/// cleanup of the call's scope.
fn cancel(id: u64, dispose: bool) {
    let ui = plugin_ui();
    let call = ui.calls.borrow_mut().remove(&id);
    let Some(call) = call else { return };
    ui.bridge.cancel_ui(id);
    if dispose {
        call.scope.dispose();
    }
    // Drops user code, so nothing may be borrowed here.
    drop(call);
}

fn stop_listening(channel: &'static str, key: u64) {
    let ui = plugin_ui();
    let (removed, last) = {
        let mut listeners = ui.listeners.borrow_mut();
        let Some(list) = listeners.get_mut(channel) else {
            return;
        };
        let removed = list
            .iter()
            .position(|e| e.key == key)
            .map(|at| list.remove(at));
        let last = list.is_empty();
        if last {
            listeners.remove(channel);
        }
        (removed, last)
    };
    if last && removed.is_some() {
        ui.bridge.unlisten(channel);
    }
    // Drops user code, so nothing may be borrowed here.
    drop(removed);
}
