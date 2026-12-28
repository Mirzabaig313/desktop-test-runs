//! Accessibility on Windows: the app's tree for UI Automation through `accesskit_windows`, and
//! the screen reader's actions carried back to the app (desktop spec §10, HC §11).
//!
//! Three parts, as on Android:
//!
//! - [`WindowsSync`], the driver's [`AccessibilitySync`]: it paces the app's tree changes with
//!   `framebind-host`'s [`Pacing`] (a routine change at most once per interval, an urgent one at
//!   once) and keeps the tree to hand over, which the window takes once the client returned
//!   ([`WindowsSync::take_work`]). Raising UI Automation's events can send the window
//!   `WM_GETOBJECT`, so a tree's events are never raised while the client runs; the focus's
//!   events (`WM_SETFOCUS`, `WM_KILLFOCUS`) are raised as the message comes, and a
//!   `WM_GETOBJECT` they send while the client runs is answered from the adapter's tree.
//! - [`AccessibilityPort`], the window's adapter. On Windows `win32::Win32Accessibility` holds
//!   `accesskit_windows::Adapter`, made with the window: AccessKit's adapter must be made before
//!   any `WM_GETOBJECT` is handled. It asks for no tree until the first `WM_GETOBJECT` for
//!   [`UIA_ROOT_OBJECT_ID`], which is the activation, as a service's first query is on Android;
//!   any other object id goes to Windows. It is dropped before the window is destroyed.
//! - The actions: UI Automation calls the adapter's providers on its own threads, so a request
//!   is only queued there (at most [`MAX_ACTIONS`]) and the window is posted
//!   [`WM_ACCESSIBILITY_ACTION`], whose turn tells the client. That handler runs inside the
//!   boundary guard: a panic there is logged as `panic=uia_action` and the request is dropped,
//!   never unwound into the provider.
//!
//! **Secrets** (D-DESKTOP-09). The core builds a secret field as a `PasswordInput` of bullets,
//! and the driver made by [`driver`] has it do so for a revealed secret too
//! (`App::mask_revealed_secrets`), so the tree never holds a secret's text. AccessKit marks a
//! `PasswordInput` `IsPassword`, and answers its value and text with the bullets: a screen
//! reader can learn the length, which the maintainer accepts, never the text. **The
//! background** replaces the adapter by a fresh one (`HostCore::foreground`'s
//! `forget_tree`), which asks for the tree again, the masked one, when a client next asks.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use accesskit::{ActionHandler, ActionRequest, TreeUpdate};
use framebind_core::{App, FieldKeyRules, FlingCurve};
use framebind_host::accessibility_pacing::Pacing;
use framebind_host::boundary::guard_callback;
use framebind_host::driver::{Driver, ShellInput};
use framebind_host::host::{AccessibilitySync, HostCore, Log};
use framebind_host::surface::SurfaceWindow;

#[cfg(target_os = "windows")]
#[expect(unsafe_code, reason = "the window's focus and the action's post")]
pub(crate) mod win32;

#[cfg(all(test, target_os = "windows"))]
#[expect(unsafe_code, reason = "the UI Automation client's COM calls")]
mod machine_tests;
#[cfg(test)]
mod tests;

/// Windows asks the window for an accessibility object; `lparam` names which.
pub(crate) const WM_GETOBJECT: u32 = 0x003D;
/// The window took the keyboard focus.
pub(crate) const WM_SETFOCUS: u32 = 0x0007;
/// `UiaRootObjectId`: UI Automation asks for the window's provider.
pub(crate) const UIA_ROOT_OBJECT_ID: i32 = -25;
/// The window's own message (`WM_APP + 2`): actions wait. It carries nothing, since any process
/// of the session can post it: the window takes the queue's own requests.
pub(crate) const WM_ACCESSIBILITY_ACTION: u32 = 0x8002;
/// Requests kept until the window's turn; past this, new ones are dropped. A screen reader
/// sends one per gesture.
pub(crate) const MAX_ACTIONS: usize = 64;
/// The entry name of a panic in the action handler: `panic=uia_action`.
const ACTION_ENTRY: &str = "uia_action";

/// Whether a `WM_GETOBJECT`'s `lparam` asks for UI Automation's root. Senders differ in how
/// they widen the id, so only its low 32 bits count, as AccessKit reads them.
pub(crate) fn asks_for_root(lparam: isize) -> bool {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the id is the low 32 bits, whatever the sender widened"
    )]
    let id = lparam as i32;
    id == UIA_ROOT_OBJECT_ID
}

/// The driver of a Windows window: the shell's input and [`WindowsSync`], with the core told to
/// mask revealed secrets in the tree (module docs).
pub(crate) fn driver<W: SurfaceWindow, I: ShellInput>(
    mut core: HostCore,
    fling: FlingCurve,
    field_keys: FieldKeyRules,
    input: I,
    errors: Log,
) -> Driver<W, I, WindowsSync> {
    core.app_mut().mask_revealed_secrets(true);
    Driver::with_accessibility(
        core,
        fling,
        field_keys,
        input,
        errors,
        WindowsSync::default(),
    )
}

/// The window's accessibility adapter (module docs). Every call comes on the window's thread.
pub(crate) trait AccessibilityPort {
    /// `WM_GETOBJECT` for [`UIA_ROOT_OBJECT_ID`]: the answer, or `None` to hand it to Windows.
    /// `initial` gives the first tree, on the first ask only.
    fn root_object(
        &self,
        wparam: usize,
        lparam: isize,
        initial: &mut dyn FnMut() -> Option<TreeUpdate>,
    ) -> Option<isize>;
    /// Hands the adapter a tree, and raises its events, when it is active.
    fn update(&self, tree: TreeUpdate);
    /// The window took or lost the focus.
    fn focus(&self, focused: bool);
    /// Replaces the adapter, with its copy of the tree, by a fresh one.
    fn fresh(&self);
    /// The actions queued since the last take, oldest first.
    fn take_actions(&self) -> Vec<ActionRequest>;
    /// Puts `requests`, taken but not told, back before the others, in their order.
    fn put_back(&self, requests: Vec<ActionRequest>);
    /// Drops the adapter, before the window is destroyed.
    fn end(&self);
}

/// A window with no adapter: every `WM_GETOBJECT` goes to Windows.
pub(crate) struct NoAccessibilityPort;

impl AccessibilityPort for NoAccessibilityPort {
    fn root_object(
        &self,
        _wparam: usize,
        _lparam: isize,
        _initial: &mut dyn FnMut() -> Option<TreeUpdate>,
    ) -> Option<isize> {
        None
    }
    fn update(&self, _tree: TreeUpdate) {}
    fn focus(&self, _focused: bool) {}
    fn fresh(&self) {}
    fn take_actions(&self) -> Vec<ActionRequest> {
        Vec::new()
    }
    fn put_back(&self, _requests: Vec<ActionRequest>) {}
    fn end(&self) {}
}

/// What the window carries out for the adapter once the client returned: a fresh adapter first,
/// then the tree.
#[derive(Default)]
pub(crate) struct AccessibilityWork {
    /// The adapter goes for a fresh one (the background, a lock).
    pub(crate) fresh: bool,
    /// The tree to hand over.
    pub(crate) tree: Option<TreeUpdate>,
}

/// The driver's [`AccessibilitySync`] on Windows (module docs). Builds nothing until a client's
/// first ask ([`WindowsSync::activate`]).
#[derive(Debug, Default)]
pub(crate) struct WindowsSync {
    pacing: Pacing,
    /// The adapter asked for a tree and takes every change.
    active: bool,
    /// The tree built for the adapter, until the window takes it.
    tree: Option<TreeUpdate>,
    /// The adapter goes for a fresh one.
    fresh: bool,
}

impl WindowsSync {
    /// The first tree, for a client's first ask: the adapter is active from then on, and the
    /// app keeps its announcements for it.
    pub(crate) fn activate(&mut self, app: &mut App) -> TreeUpdate {
        self.active = true;
        self.tree = None;
        self.pacing.tree_built();
        app.set_accessibility_active(true);
        app.accessibility_tree()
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

impl AccessibilitySync for WindowsSync {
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

/// The actions the adapter's providers queued, shared with UI Automation's threads.
#[derive(Clone, Default)]
pub(crate) struct ActionQueue(Arc<Mutex<VecDeque<ActionRequest>>>);

impl ActionQueue {
    /// Keeps `request`, unless [`MAX_ACTIONS`] wait. True when kept.
    fn push(&self, request: ActionRequest) -> bool {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let room = queue.len() < MAX_ACTIONS;
        if room {
            queue.push_back(request);
        }
        room
    }

    /// Puts `requests` back before the others, in their order; past [`MAX_ACTIONS`] the newest go.
    #[cfg(any(test, target_os = "windows"))]
    pub(crate) fn put_back(&self, requests: Vec<ActionRequest>) {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for request in requests.into_iter().rev() {
            queue.push_front(request);
        }
        queue.truncate(MAX_ACTIONS);
    }

    /// Every request, oldest first.
    pub(crate) fn take(&self) -> Vec<ActionRequest> {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        queue.drain(..).collect()
    }
}

/// The adapter's action handler: queues the request and nudges the window, inside the boundary
/// guard (module docs).
pub(crate) struct QueuedActions {
    pub(crate) queue: ActionQueue,
    /// Posts [`WM_ACCESSIBILITY_ACTION`].
    pub(crate) nudge: Arc<dyn Fn() + Send + Sync>,
    pub(crate) errors: Log,
}

impl ActionHandler for QueuedActions {
    fn do_action(&mut self, request: ActionRequest) {
        let (queue, nudge) = (&self.queue, &self.nudge);
        guard_callback(&*self.errors, ACTION_ENTRY, (), || {
            if queue.push(request) {
                nudge();
            }
        });
    }
}
