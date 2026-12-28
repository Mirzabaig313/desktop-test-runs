//! The app's tree for UI Automation, through `accesskit_windows`, and the screen reader's actions
//! carried back to the app.
//!
//! Raising UI Automation's events can send the window `WM_GETOBJECT`. So [`WindowsSync`] only keeps
//! the tree, and the window hands it to the [`AccessibilityPort`] once its client has returned.
//!
//! The tree never holds the text of a secret field: it gets bullets, also while the secret is
//! revealed. A screen reader can learn the length.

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

pub(crate) const WM_GETOBJECT: u32 = 0x003D;
pub(crate) const WM_SETFOCUS: u32 = 0x0007;
/// `UiaRootObjectId`: UI Automation asks for the window's provider.
pub(crate) const UIA_ROOT_OBJECT_ID: i32 = -25;
/// `WM_APP + 2`: actions wait in the queue. It carries nothing, since any process of the session
/// can post it.
pub(crate) const WM_ACCESSIBILITY_ACTION: u32 = 0x8002;
/// Most requests that wait for the window. Newer ones are dropped.
pub(crate) const MAX_ACTIONS: usize = 64;
const ACTION_ENTRY: &str = "uia_action";

/// Whether a `WM_GETOBJECT` asks for UI Automation's root. Senders widen the id in different ways,
/// so only the low 32 bits count.
pub(crate) fn asks_for_root(lparam: isize) -> bool {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the id is the low 32 bits, whatever the sender widened"
    )]
    let id = lparam as i32;
    id == UIA_ROOT_OBJECT_ID
}

/// The driver of a Windows window. Its core masks revealed secrets in the accessibility tree.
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

/// The window's accessibility adapter, called on the window's thread only.
pub(crate) trait AccessibilityPort {
    /// Answers a `WM_GETOBJECT` for [`UIA_ROOT_OBJECT_ID`]. `None` leaves it to Windows. `initial`
    /// gives the first tree and is called on the first ask only.
    fn root_object(
        &self,
        wparam: usize,
        lparam: isize,
        initial: &mut dyn FnMut() -> Option<TreeUpdate>,
    ) -> Option<isize>;
    /// Hands over a tree and raises its events, if the adapter is active.
    fn update(&self, tree: TreeUpdate);
    fn focus(&self, focused: bool);
    /// Replaces the adapter and its copy of the tree. The new one asks for a tree when a client
    /// next asks.
    fn fresh(&self);
    /// The queued actions, oldest first.
    fn take_actions(&self) -> Vec<ActionRequest>;
    /// Puts requests that were taken but not delivered back in front, in their order.
    fn put_back(&self, requests: Vec<ActionRequest>);
    /// Drops the adapter. Called before the window is destroyed.
    fn end(&self);
}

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

/// What the window does for the adapter once the client has returned: `fresh` first, then `tree`.
#[derive(Default)]
pub(crate) struct AccessibilityWork {
    pub(crate) fresh: bool,
    pub(crate) tree: Option<TreeUpdate>,
}

/// The driver's [`AccessibilitySync`]. Builds no tree before a client's first ask.
#[derive(Debug, Default)]
pub(crate) struct WindowsSync {
    pacing: Pacing,
    /// The adapter has asked for a tree and takes every change.
    active: bool,
    /// Waits until the window takes it.
    tree: Option<TreeUpdate>,
    /// The adapter has to be replaced.
    fresh: bool,
}

impl WindowsSync {
    /// The first tree. From here on the adapter is active and the app keeps its announcements.
    pub(crate) fn activate(&mut self, app: &mut App) -> TreeUpdate {
        self.active = true;
        self.tree = None;
        self.pacing.tree_built();
        app.set_accessibility_active(true);
        app.accessibility_tree()
    }

    pub(crate) fn take_work(&mut self) -> AccessibilityWork {
        AccessibilityWork {
            fresh: std::mem::take(&mut self.fresh),
            tree: self.tree.take(),
        }
    }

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

    fn forget_tree(&mut self) {
        self.active = false;
        self.tree = None;
        self.fresh = true;
        self.pacing.forget_tree();
    }
}

/// The queued actions, shared with UI Automation's threads.
#[derive(Clone, Default)]
pub(crate) struct ActionQueue(Arc<Mutex<VecDeque<ActionRequest>>>);

impl ActionQueue {
    /// False when the queue is full.
    fn push(&self, request: ActionRequest) -> bool {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let room = queue.len() < MAX_ACTIONS;
        if room {
            queue.push_back(request);
        }
        room
    }

    /// Past [`MAX_ACTIONS`] the newest requests go.
    #[cfg(any(test, target_os = "windows"))]
    pub(crate) fn put_back(&self, requests: Vec<ActionRequest>) {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for request in requests.into_iter().rev() {
            queue.push_front(request);
        }
        queue.truncate(MAX_ACTIONS);
    }

    pub(crate) fn take(&self) -> Vec<ActionRequest> {
        let mut queue = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        queue.drain(..).collect()
    }
}

/// The adapter's action handler. UI Automation calls it on its own threads, so it only queues the
/// request and wakes the window. A panic must not unwind into the provider.
pub(crate) struct QueuedActions {
    pub(crate) queue: ActionQueue,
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
