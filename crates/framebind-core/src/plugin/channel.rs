//! A plugin's channel and its two front ends: callbacks and signals on the UI thread, and a
//! blocking handle for other threads.
//!
//! The UI thread's callbacks and listeners live in [`PluginUi`], a runtime extension (as the
//! outbox of platform requests is), so widget code reaches them through the runtime and no
//! `App` is needed. They never enter the bridge: the bridge holds only data, behind its lock,
//! and user code runs on the UI thread with no lock and no `RefCell` borrow held.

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

/// A plugin's channel. `Copy`; declare it as a `const` in the plugin crate.
///
/// Its author says whether it carries secrets: [`Channel::secret`] or [`Channel::plain`]. There is
/// no third way to make one, so the choice cannot be forgotten:
///
/// ```compile_fail,E0599
/// use framebind_core::plugin::Channel;
/// const VAULT: Channel = Channel::new("com.example.vault");
/// ```
///
/// The native half says the same (`Plugin.sensitive` in Kotlin, which has no default).
#[derive(Clone, Copy, Debug)]
pub struct Channel {
    name: &'static str,
    sensitive: bool,
    max_message: usize,
}

impl Channel {
    /// A channel named `name` (reverse-DNS style, `com.example.battery`) that carries no secret,
    /// with a 1 MiB message limit. Its payloads are **not wiped** after their use. For a password, a key, a token, or a user's own text or files, use
    /// [`Channel::secret`].
    pub const fn plain(name: &'static str) -> Channel {
        Channel::with_flag(name, false)
    }

    /// A channel named `name` (reverse-DNS style, `com.example.vault`) that carries secrets, with
    /// a 1 MiB message limit. It is sensitive: every Rust buffer that held one of its payloads is
    /// wiped once delivered or dropped. A reply comes as a [`Payload`], which wipes itself when it
    /// drops.
    ///
    /// A channel name has one declaration (one `const`): calls use the flag and limit of the
    /// `Channel` value they are made with, and listeners on one name share the bridge's queue,
    /// which is sensitive if any of them is.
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

    /// Sets the largest message, in bytes, either way. A call over it is refused with
    /// [`PluginError::TooLarge`] and not sent; a reply over it becomes `TooLarge`; an event
    /// over it is dropped.
    #[must_use]
    pub const fn max_message(self, bytes: usize) -> Channel {
        Channel {
            max_message: bytes,
            ..self
        }
    }

    /// The channel's name, which the native side is registered under.
    pub const fn name(&self) -> &'static str {
        self.name
    }

    /// Whether the channel is sensitive ([`Channel::secret`]). A host checks a message
    /// against it, and a plugin's test ties its platform half's channel to its Rust half's.
    pub const fn is_sensitive(&self) -> bool {
        self.sensitive
    }

    /// The largest message, in bytes, either way ([`Channel::max_message`]; 1 MiB unless
    /// set). A host checks a message against it, and a plugin's test ties its platform half's
    /// channel to its Rust half's.
    pub const fn message_limit(&self) -> usize {
        self.max_message
    }

    /// UI thread, inside the runtime. `on_reply` runs once on the UI thread, in
    /// `App::deliver_plugin`, unless the calling scope ends first: then the native side
    /// gets `Outgoing::Cancel` and `on_reply` never runs.
    ///
    /// Every failure, even one known at once (a payload over the limit), is delivered the same
    /// way, never from inside `call`. A call made before the host ever set a native side (in
    /// the root view's build, say) is held, not failed: the first
    /// [`set_native`](super::PluginBridge::set_native) sends it, in call order. A delivery
    /// while there is still none answers it `Missing`, as it does a call made when more than
    /// [`MAX_HELD_CALLS`](super::MAX_HELD_CALLS) are held. Cancelling a held call sends
    /// nothing. Once a native side was set, nothing is held. Made by a handler, the call belongs to
    /// the scope the handler was made in, as an [`after`](crate::after) timer does, so the
    /// next tap does not cancel it.
    ///
    /// `on_reply` runs inside the scope the call belongs to: a signal or effect it creates
    /// lives as long as that scope (an element's, say), not just until the next reply. Keep
    /// what should go sooner in a scope of its own.
    ///
    /// On a sensitive channel the reply's [`Payload`] wipes itself when it drops (after the
    /// callback, or if the callback panics).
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

    /// A call whose scope was already disposed: `on_cleanup` would never run, so it could
    /// never be cancelled. None is made.
    fn never_made(&self, payload: Vec<u8>) -> CallHandle {
        let mut payload = payload;
        if self.sensitive {
            wipe(&mut payload);
        }
        CallHandle { id: None }
    }

    /// Sends a call that belongs to `owner`, whose end cancels it.
    fn start(
        &self,
        owner: Option<Scope>,
        method: u32,
        payload: Vec<u8>,
        on_reply: Box<dyn FnOnce(Result<Payload, PluginError>)>,
    ) -> CallHandle {
        let ui = plugin_ui();
        // Its own scope, freed at delivery, so a long-lived owner does not collect one cleanup
        // per call it ever made.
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
        // A native side's panic in `send` goes on now that the callback waits for the
        // `HostGone` the bridge queued for it.
        if let Err(panic) = sent {
            std::panic::resume_unwind(panic);
        }
        CallHandle { id: Some(id) }
    }

    /// [`Channel::call`] into a signal: `None` while pending, then the result.
    ///
    /// The signal and the call belong to the same scope, the current one (inside a handler,
    /// that call's scope, like anything else the handler makes): when it ends, a pending call is
    /// cancelled and the stored [`Payload`] drops, wiped if sensitive. Reading with `get`
    /// clones the payload; each clone wipes itself too.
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
            // The call ends with the signal's scope, so this is a guard: a refused value is a
            // `Payload`, wiped as it drops.
            result.try_set(Some(r));
        };
        self.start(Scope::current(), method, payload, Box::new(on_reply));
        result
    }

    /// UI thread. `on_event` runs for each event while the calling scope lives, or until
    /// [`ListenHandle::stop`]; dropping the handle changes nothing. The first listener on a
    /// channel sends `Outgoing::Listen`; the last one leaving sends `Unlisten`.
    ///
    /// Made by a handler, the listener belongs to the scope the handler was made in, so a
    /// handler that listens on every tap adds one more listener per tap, each living until that
    /// scope (the element) goes. Each run of `on_event` gets a fresh scope, as a handler call
    /// does. The payload is wiped once every listener has seen it, on a plain channel too.
    ///
    /// A listener hears only events that arrived after it started listening (one made during a
    /// delivery does not hear the rest of that delivery's events), and only those within its
    /// own channel's limit.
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
        // The runs belong to `owner`, not to `scope`: a listener that stops itself frees `scope`,
        // and what that run makes after the stop (a call, another listener) still lives.
        let run: Listener = Rc::new(RefCell::new((CallScopes::under(owner), Box::new(on_event))));
        // For every listener (the largest limit is the channel's); only the first tells the
        // native side.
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

    /// UI thread, inside the runtime: a handle other threads may use.
    ///
    /// # Panics
    ///
    /// Outside [`Runtime::enter`](crate::Runtime::enter).
    pub fn blocking(&self) -> BlockingChannel {
        BlockingChannel::new(plugin_ui().bridge.clone(), *self)
    }
}

/// A call made with [`Channel::call`], to cancel it before its scope ends.
#[derive(Debug)]
pub struct CallHandle {
    /// `None` for a call never made (its scope was already disposed).
    id: Option<u64>,
}

impl CallHandle {
    /// Cancels the call as the end of its scope would: the native side gets
    /// `Outgoing::Cancel` and the callback never runs. Nothing happens once it ran.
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

/// A listener made with [`Channel::listen`], to stop it before its scope ends. Dropping the
/// handle does not stop it.
#[derive(Debug)]
pub struct ListenHandle {
    /// The listener's own scope, whose cleanup stops it. `None` for a listener never made (its
    /// scope was already disposed).
    scope: Option<Scope>,
}

impl ListenHandle {
    /// Stops the listener as the end of its scope would: it hears no more events, not even those
    /// already waiting for the next delivery, and the last one leaving sends the native side
    /// `Outgoing::Unlisten`. Nothing happens once its scope ended.
    ///
    /// It may be called from inside the listener: that run finishes, and what it made with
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

/// A UI call waiting for its reply.
struct PendingCall {
    /// Where `on_reply` runs: the scope the call belongs to.
    owner: Option<Scope>,
    /// The call's own scope, below `owner`, whose cleanup cancels the call.
    scope: Scope,
    on_reply: Box<dyn FnOnce(Result<Payload, PluginError>)>,
}

/// A listener's runs: the scopes they get, and the function.
type Listener = Rc<RefCell<(CallScopes, Box<dyn FnMut(u32, &[u8])>)>>;

#[derive(Clone)]
struct ListenerEntry {
    key: u64,
    /// The stamp of the first event it may hear.
    from: u64,
    /// Its own channel's message limit.
    limit: usize,
    run: Listener,
}

/// The UI thread's side of the plugin channel, one per runtime. The `App` makes it first thing,
/// on the UI thread, which the bridge records.
pub(crate) struct PluginUi {
    pub(crate) bridge: PluginBridge,
    calls: RefCell<HashMap<u64, PendingCall>>,
    /// Each channel's listeners, in the order they were made, by key.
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

/// What one delivery did: whether a callback or listener ran, and the first panic one raised.
pub(crate) struct Delivered {
    pub(crate) ran: bool,
    pub(crate) panic: Option<PanicPayload>,
}

impl Delivered {
    /// Keeps `panic` when it is this delivery's first; drops a later one's payload safely.
    pub(crate) fn keep_panic(&mut self, panic: PanicPayload) {
        keep_first_panic(&mut self.panic, panic);
    }
}

impl PluginUi {
    /// Runs the waiting reply callbacks, then the event listeners, in arrival order. A
    /// panicking one does not stop the rest; the first panic is handed back for the caller to
    /// re-raise once it has flushed. Inside the runtime.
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
            // Cancelled before delivery (also by an earlier callback of this delivery): the
            // reply drops here, its payload wiped if sensitive.
            let Some(call) = call else { continue };
            // Its cleanup finds the call gone and does nothing.
            call.scope.dispose();
            // The owner goes before its call's scope, which cancels the call: not reached.
            if call.owner.is_some_and(|owner| !owner.is_alive()) {
                continue;
            }
            // Moved into the callback; dropped there or on its unwind, wiped if sensitive.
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
                // The last owner of a listener stopped meanwhile: dropping it runs the cleanups of
                // its last run, user code whose panic must not end the delivery.
                if let Err(panic) = catch_unwind(AssertUnwindSafe(|| drop(entry))) {
                    done.keep_panic(panic);
                }
            }
            // `event` drops here, after every listener, and is wiped.
        }
        done
    }

    /// Runs `entry`'s listener for `event`, unless the event is not for it.
    fn hear(&self, entry: &ListenerEntry, event: &Event, done: &mut Delivered) {
        if event.stamp < entry.from || event.payload.len() > entry.limit {
            return;
        }
        // One an earlier listener removed (by its handle or by ending its scope) hears no more.
        if !self.is_listening(event.channel, entry.key) {
            return;
        }
        // Busy only if a listener runs a delivery itself: it is not called again.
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

    /// The listeners kept, on every channel.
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

/// Cancels UI call `id` if its callback has not run. `dispose` frees the call's scope too
/// (not from its own cleanup, which runs while it is being freed).
fn cancel(id: u64, dispose: bool) {
    let ui = plugin_ui();
    let call = ui.calls.borrow_mut().remove(&id);
    let Some(call) = call else { return };
    ui.bridge.cancel_ui(id);
    if dispose {
        call.scope.dispose();
    }
    // The callback (user code) drops here, with no borrow held.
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
    // The listener (user code, and its last call's scope) drops here, with no borrow held.
    drop(removed);
}
