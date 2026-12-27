//! Accessibility on Linux: the app's tree for AT-SPI through `accesskit_unix`, and the screen
//! reader's actions carried back to the app (desktop spec §10, HC §11).
//!
//! Three parts, as on Windows:
//!
//! - [`LinuxSync`], the driver's [`AccessibilitySync`]: it paces the app's tree changes with
//!   `framebind-host`'s [`Pacing`] (a routine change at most once per interval, an urgent one at
//!   once) and keeps the tree, which the window hands over after each call into the driver
//!   ([`LinuxSync::take_work`]).
//! - [`LinuxAccessibility`], the window's adapter. **Watch first** (D-DESKTOP-10): the adapter is
//!   made once the `framebind-dbus` thread says that a screen reader is on (`org.a11y.Status`
//!   `IsEnabled`, `crate::dbus`), and kept from then on: the crate's own activation and
//!   deactivation govern it. `accesskit_unix`
//!   starts a thread of its own, unnamed, with its own session-bus connection, at its first
//!   adapter, and that thread lives until the process exits; with no screen reader the host makes
//!   no adapter, so there is neither. The adapter's handlers run on that thread: they only note
//!   what came in [`Signals`] and call the wake hook, and the window carries it out at its wake
//!   ([`LinuxAccessibility::take_signals`]). The activation asks for no tree there: the window
//!   builds it and hands it over (`update_if_active`), as a full tree.
//! - The actions: a request is queued (at most [`MAX_ACTIONS`]; past it, new ones are dropped)
//!   and the window told through the wake hook. Every handler runs inside the boundary guard: a
//!   panic there is one `panic=atspi_action` (or `atspi_activation`) line and the call is
//!   dropped, never unwound into the adapter's thread.
//!
//! **Secrets** (D-DESKTOP-09). The core builds a secret field as a `PasswordInput` of bullets,
//! and the driver made by [`driver`] has it do so for a revealed secret too
//! (`App::mask_revealed_secrets`), so the tree never holds a secret's text. AccessKit's AT-SPI
//! side gives a `PasswordInput` the role `PasswordText`, answers its Text interface from the
//! tree's text runs (the bullets) and gives it no Value interface (that is numeric only): a
//! screen reader can learn the length, which the maintainer accepts, never the text. **The
//! background** replaces the adapter by a fresh one (`HostCore::foreground`'s `forget_tree`),
//! which the adapter's thread activates again, and the window hands it the masked tree.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use accesskit::{
    ActionData, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate,
};
use framebind_core::{App, FieldKeyRules, FlingCurve};
use framebind_host::accessibility_pacing::Pacing;
use framebind_host::boundary::guard_callback;
use framebind_host::driver::{Driver, ShellInput};
use framebind_host::host::{AccessibilitySync, HostCore, Log};
use framebind_host::surface::SurfaceWindow;

#[cfg(target_os = "linux")]
pub(crate) mod unix;

#[cfg(all(test, target_os = "linux"))]
mod machine_tests;
#[cfg(test)]
mod tests;

/// Requests kept until the window's wake; past this, new ones are dropped. A screen reader
/// sends one per gesture.
pub(crate) const MAX_ACTIONS: usize = 64;
/// The entry name of a panic in the action handler: `panic=atspi_action`.
const ACTION_ENTRY: &str = "atspi_action";
/// The entry name of a panic in the activation or deactivation handler.
const ACTIVATION_ENTRY: &str = "atspi_activation";

/// The driver of a Linux window: the shell's input and [`LinuxSync`], with the core told to mask
/// revealed secrets in the tree (module docs).
pub(crate) fn driver<W: SurfaceWindow, I: ShellInput>(
    mut core: HostCore,
    fling: FlingCurve,
    field_keys: FieldKeyRules,
    input: I,
    errors: Log,
) -> Driver<W, I, LinuxSync> {
    core.app_mut().mask_revealed_secrets(true);
    Driver::with_accessibility(core, fling, field_keys, input, errors, LinuxSync::default())
}

/// What the window carries out for the adapter after a call into the driver: a fresh adapter
/// first, then the tree.
#[derive(Default)]
pub(crate) struct AccessibilityWork {
    /// The adapter goes for a fresh one (the background, a lock).
    pub(crate) fresh: bool,
    /// The tree to hand over.
    pub(crate) tree: Option<TreeUpdate>,
}

/// The driver's [`AccessibilitySync`] on Linux (module docs). Builds nothing until the adapter
/// is activated ([`LinuxSync::activate`]).
#[derive(Debug, Default)]
pub(crate) struct LinuxSync {
    pacing: Pacing,
    /// The adapter was activated and takes every change.
    active: bool,
    /// The tree built for the adapter, until the window takes it.
    tree: Option<TreeUpdate>,
    /// The adapter goes for a fresh one.
    fresh: bool,
}

impl LinuxSync {
    /// The first tree, for the adapter's activation: the adapter is active from then on, and the
    /// app keeps its announcements for it.
    pub(crate) fn activate(&mut self, app: &mut App) -> TreeUpdate {
        self.active = true;
        self.tree = None;
        self.pacing.tree_built();
        app.set_accessibility_active(true);
        app.accessibility_tree()
    }

    /// The adapter went: nothing is built until the next activation.
    pub(crate) fn deactivate(&mut self, app: &mut App) {
        self.active = false;
        self.tree = None;
        self.pacing.forget_tree();
        app.set_accessibility_active(false);
    }

    /// What the window carries out for the adapter, taken.
    pub(crate) fn take_work(&mut self) -> AccessibilityWork {
        AccessibilityWork {
            fresh: std::mem::take(&mut self.fresh),
            tree: self.tree.take(),
        }
    }

    /// Builds the tree for the adapter, when it is active.
    fn build(&mut self, app: &mut App) {
        if self.active {
            self.pacing.tree_built();
            self.tree = Some(app.accessibility_tree());
        }
    }
}

impl AccessibilitySync for LinuxSync {
    fn sync(&mut self, app: &mut App, _density: f32, now_ns: Option<i64>) {
        let send = self.pacing.should_send(app.accessibility_urgency(), now_ns);
        if send && app.take_accessibility_change() {
            self.build(app);
            self.pacing.sent(now_ns);
        }
    }

    fn update(&mut self, app: &mut App, _density: f32) {
        self.build(app);
    }

    fn trees_built(&self) -> u32 {
        self.pacing.trees_built()
    }

    fn deadline_ns(&self, app: &App) -> Option<i64> {
        self.pacing.deadline_ns(app.accessibility_urgency())
    }

    /// The tree not yet handed over goes with the adapter.
    fn forget_tree(&mut self) {
        self.active = false;
        self.tree = None;
        self.fresh = true;
        self.pacing.forget_tree();
    }
}

/// What one adapter's handlers tell the window, from the adapter's thread: the last word on its
/// activation and the queued actions. Each adapter has its own, so a late call of a dropped one
/// reaches nothing.
pub(crate) struct Signals {
    state: Mutex<SignalState>,
    wake: Arc<dyn Fn() + Send + Sync>,
    errors: Log,
}

#[derive(Default)]
struct SignalState {
    /// Activated (`true`) or deactivated since the window last took it: the last word.
    activation: Option<bool>,
    actions: VecDeque<ActionRequest>,
}

impl Signals {
    /// Signals whose every word calls `wake`, and whose handlers' panics go to `errors`.
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>, errors: Log) -> Arc<Signals> {
        Arc::new(Signals {
            state: Mutex::new(SignalState::default()),
            wake,
            errors,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SignalState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The adapter was activated or deactivated: noted, and the window woken, inside the guard.
    fn activation(&self, active: bool) {
        guard_callback(&*self.errors, ACTIVATION_ENTRY, (), || {
            self.lock().activation = Some(active);
            (self.wake)();
        });
    }

    /// Keeps `request`, unless [`MAX_ACTIONS`] wait, and wakes the window, inside the guard. A
    /// request that carries a string (`ActionData::Value`) is dropped first: no peer's text is
    /// held, and none reaches a field, the secret one included.
    fn action(&self, request: ActionRequest) {
        if matches!(request.data, Some(ActionData::Value(_))) {
            return;
        }
        guard_callback(&*self.errors, ACTION_ENTRY, (), || {
            let kept = {
                let mut state = self.lock();
                let room = state.actions.len() < MAX_ACTIONS;
                if room {
                    state.actions.push_back(request);
                }
                room
            };
            if kept {
                (self.wake)();
            }
        });
    }

    /// The last word on the activation since the last take.
    fn take_activation(&self) -> Option<bool> {
        self.lock().activation.take()
    }

    /// Every request, oldest first.
    fn take_actions(&self) -> Vec<ActionRequest> {
        self.lock().actions.drain(..).collect()
    }
}

/// The adapter's three handlers over its [`Signals`]; the adapter's thread calls them.
pub(crate) struct Handlers(pub(crate) Arc<Signals>);

impl ActivationHandler for Handlers {
    /// No tree here: the window builds it on its own thread and hands it over.
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.0.activation(true);
        None
    }
}

impl DeactivationHandler for Handlers {
    fn deactivate_accessibility(&mut self) {
        self.0.activation(false);
    }
}

impl ActionHandler for Handlers {
    fn do_action(&mut self, request: ActionRequest) {
        self.0.action(request);
    }
}

/// What the window asks of an adapter; `unix::UnixAdapter` is AccessKit's.
pub(crate) trait AdapterHandle {
    /// Hands the adapter `tree` when it was activated; a full tree after an activation.
    fn update_if_active(&mut self, tree: TreeUpdate);
    /// The window took or lost the keyboard's focus.
    fn focus(&mut self, focused: bool);
}

/// Makes an adapter whose handlers report to the signals given.
pub(crate) type MakeAdapter<A> = Box<dyn Fn(&Arc<Signals>) -> A>;

/// The window's adapter while a screen reader is on (module docs). Every call comes on the
/// window's thread.
pub(crate) struct LinuxAccessibility<A: AdapterHandle> {
    make: MakeAdapter<A>,
    wake: Arc<dyn Fn() + Send + Sync>,
    errors: Log,
    focused: bool,
    adapter: Option<(A, Arc<Signals>)>,
}

impl<A: AdapterHandle> LinuxAccessibility<A> {
    /// No adapter until a screen reader is on; `make` makes one then.
    pub(crate) fn new(
        make: MakeAdapter<A>,
        wake: Arc<dyn Fn() + Send + Sync>,
        errors: Log,
    ) -> LinuxAccessibility<A> {
        LinuxAccessibility {
            make,
            wake,
            errors,
            focused: false,
            adapter: None,
        }
    }

    /// Whether an adapter is there.
    #[cfg(test)]
    pub(crate) fn has_adapter(&self) -> bool {
        self.adapter.is_some()
    }

    /// The bus says that a screen reader is `on`: the adapter is made, once. It is kept when the
    /// screen reader goes off: the crate's own thread, which lives on anyway, then deactivates it
    /// through its handler, and activates it again when one comes back, so a switch that flaps
    /// makes nothing new.
    pub(crate) fn screen_reader(&mut self, on: bool) {
        if on && self.adapter.is_none() {
            self.adapter = Some(self.made());
        }
    }

    /// A new adapter with fresh signals, told the window's focus.
    fn made(&self) -> (A, Arc<Signals>) {
        let signals = Signals::new(Arc::clone(&self.wake), self.errors.clone());
        let mut adapter = (self.make)(&signals);
        adapter.focus(self.focused);
        (adapter, signals)
    }

    /// What the adapter's thread told since the last call: an activation builds the first tree
    /// and hands it over, a deactivation stops the builds. Returns the actions queued, oldest
    /// first, for the window to run.
    pub(crate) fn take_signals(
        &mut self,
        sync: &mut LinuxSync,
        app: &mut App,
    ) -> Vec<ActionRequest> {
        let Some((adapter, signals)) = self.adapter.as_mut() else {
            return Vec::new();
        };
        match signals.take_activation() {
            Some(true) => adapter.update_if_active(sync.activate(app)),
            Some(false) => sync.deactivate(app),
            None => {}
        }
        signals.take_actions()
    }

    /// Carries out `work`: a fresh adapter first, then the tree.
    pub(crate) fn carry_out(&mut self, work: AccessibilityWork) {
        if work.fresh && self.adapter.is_some() {
            // The old one goes first, with its copy of the tree.
            self.adapter = None;
            self.adapter = Some(self.made());
        }
        if let (Some(tree), Some((adapter, _))) = (work.tree, self.adapter.as_mut()) {
            adapter.update_if_active(tree);
        }
    }

    /// The window took or lost the keyboard's focus.
    pub(crate) fn focus(&mut self, focused: bool) {
        self.focused = focused;
        if let Some((adapter, _)) = self.adapter.as_mut() {
            adapter.focus(focused);
        }
    }

    /// Drops the adapter, before the window's objects and the bus's connection end.
    pub(crate) fn end(&mut self) {
        self.adapter = None;
    }
}
