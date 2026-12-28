//! The accessibility bridge: AccessKit's Android adapter fed with the app's tree, and TalkBack's
//! actions carried back to the app.
//!
//! Java's values are checked here. Events are queued, not raised: raising one can call back into
//! the view's node provider, so `nativeA11yFlush` does it after the host borrow has ended.
//!
//! The app's tree is in dp under a root that scales it to px. That covers bounds and hit testing
//! but not scroll positions, which [`scale_scroll`] converts.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use accesskit::{ActionHandler, ActionRequest, ActivationHandler, Node, TreeUpdate};
use accesskit_android::jni::Env;
use accesskit_android::jni::errors::Result as JniResult;
use accesskit_android::jni::objects::JObject;
use accesskit_android::{Adapter, PlatformAction, QueuedEvents};
use framebind_core::App;
use framebind_text::unwind::drop_panic_payload;

use framebind_host::accessibility_pacing::{Pacing, PendingEvents};
use framebind_host::host::AccessibilitySync;

/// `AccessibilityNodeProvider.HOST_VIEW_ID`, the tree's root.
pub const HOST_VIEW_ID: i32 = -1;
/// `AccessibilityNodeInfo.FOCUS_INPUT`.
pub const FOCUS_INPUT: i32 = 1;
/// `AccessibilityNodeInfo.FOCUS_ACCESSIBILITY`, TalkBack's cursor.
pub const FOCUS_ACCESSIBILITY: i32 = 2;
/// `MotionEvent` hover actions. Touch exploration sends a finger on the screen as hovers.
pub const ACTION_HOVER_MOVE: i32 = 7;
pub const ACTION_HOVER_ENTER: i32 = 9;
pub const ACTION_HOVER_EXIT: i32 = 10;

/// The host view (-1) or a node (0 and up).
pub fn virtual_id(id: i32) -> Option<i32> {
    (id >= HOST_VIEW_ID).then_some(id)
}

/// `focus_type` when it is one `AccessibilityNodeProvider.findFocus` knows.
pub fn focus_type(focus_type: i32) -> Option<i32> {
    matches!(focus_type, FOCUS_INPUT | FOCUS_ACCESSIBILITY).then_some(focus_type)
}

/// A hover action at a finite point.
pub fn hover(action: i32, x: f32, y: f32) -> Option<(i32, f32, f32)> {
    let known = matches!(
        action,
        ACTION_HOVER_MOVE | ACTION_HOVER_ENTER | ACTION_HOVER_EXIT
    );
    (known && x.is_finite() && y.is_finite()).then_some((action, x, y))
}

/// What Java's `performAction` answers. `queued` says whether the adapter took the action, `ran`
/// whether the app carried it out, `None` when the adapter did not ask it. False makes TalkBack
/// play its "nothing happened" cue.
pub fn accepted(queued: bool, ran: Option<bool>) -> bool {
    queued && ran.unwrap_or(true)
}

/// `AccessibilityNodeInfo` action codes.
const ACTION_NEXT_AT_MOVEMENT_GRANULARITY: i32 = 1 << 8;
const ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY: i32 = 1 << 9;
const ACTION_SET_SELECTION: i32 = 1 << 17;

/// Whether the adapter shows `action` in its own tree before it asks the app. Only the text
/// selection moves do, and they have to be undone when the app refuses.
pub fn optimistic(action: i32) -> bool {
    matches!(
        action,
        ACTION_SET_SELECTION
            | ACTION_NEXT_AT_MOVEMENT_GRANULARITY
            | ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY
    )
}

type ScrollProp = (fn(&Node) -> Option<f64>, fn(&mut Node, f64));
const SCROLL_PROPS: [ScrollProp; 6] = [
    (Node::scroll_x, Node::set_scroll_x),
    (Node::scroll_x_min, Node::set_scroll_x_min),
    (Node::scroll_x_max, Node::set_scroll_x_max),
    (Node::scroll_y, Node::set_scroll_y),
    (Node::scroll_y_min, Node::set_scroll_y_min),
    (Node::scroll_y_max, Node::set_scroll_y_max),
];

/// Converts scroll positions and ranges to physical px, which Android expects in
/// `TYPE_VIEW_SCROLLED` events. The root's transform scales only bounds.
pub fn scale_scroll(update: &mut TreeUpdate, px_per_dp: f32) {
    let scale = f64::from(px_per_dp);
    for (_, node) in &mut update.nodes {
        for (get, set) in SCROLL_PROPS {
            if let Some(v) = get(node) {
                set(node, v * scale);
            }
        }
    }
}

/// The app's whole tree, built from the last paint, as the adapter takes it.
pub fn tree(app: &mut App, px_per_dp: f32) -> TreeUpdate {
    let mut update = app.accessibility_tree();
    scale_scroll(&mut update, px_per_dp);
    update
}

struct Activation<'a> {
    app: &'a mut App,
    px_per_dp: f32,
    pacing: &'a mut Pacing,
    #[cfg(test)]
    last: &'a mut Option<TreeUpdate>,
}

impl Activation<'_> {
    fn build(&mut self) -> TreeUpdate {
        self.pacing.tree_built();
        // A service listens from now on, so the app keeps its announcements.
        self.app.set_accessibility_active(true);
        let update = tree(self.app, self.px_per_dp);
        #[cfg(test)]
        {
            *self.last = Some(update.clone());
        }
        update
    }
}

impl ActivationHandler for Activation<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        // Never `None`: the adapter would put up a placeholder root, on which every action fails
        // until the next update.
        Some(self.build())
    }
}

pub(crate) struct Actions<'a> {
    app: &'a mut App,
    /// Set when the app did something.
    frame_due: &'a mut bool,
    /// Whether the app carried the request out, or `None` when it was not asked.
    ran: Option<bool>,
}

impl ActionHandler for Actions<'_> {
    fn do_action(&mut self, request: ActionRequest) {
        let ran = self.app.accessibility_action(request);
        *self.frame_due |= ran;
        self.ran = Some(ran);
    }
}

/// The adapter and the events it queued. UI thread only.
///
/// A [routine](framebind_core::AccessibilityChange::Routine) change, such as a scroll or an
/// animation, goes out at most once per interval, as building and diffing the tree on every frame
/// would be wasted. The last one goes out at [`A11y::deadline_ns`]. An
/// [urgent](framebind_core::AccessibilityChange::Urgent) change, such as the focus, typing or an
/// announcement, never waits and takes a held one along.
pub struct A11y {
    adapter: Adapter,
    /// Oldest first.
    pending: PendingEvents<QueuedEvents>,
    pacing: Pacing,
    #[cfg(test)]
    last: Option<TreeUpdate>,
    #[cfg(test)]
    reverts: u32,
}

fn fresh_adapter() -> Adapter {
    let mut adapter = Adapter::default();
    // The view is marked data-sensitive too (API 34 and later), but the adapter sends its events
    // through the view's parent, which that flag may not reach.
    adapter.set_data_sensitive(true);
    adapter
}

impl Default for A11y {
    fn default() -> A11y {
        A11y {
            adapter: fresh_adapter(),
            pending: PendingEvents::default(),
            pacing: Pacing::default(),
            #[cfg(test)]
            last: None,
            #[cfg(test)]
            reverts: 0,
        }
    }
}

impl A11y {
    /// Sets how long routine changes wait. 0 sends every change at once.
    pub fn set_interval_ms(&mut self, ms: i64) {
        self.pacing.set_interval_ms(ms);
    }

    /// Accessibility was turned off. Replaces the adapter, which has a copy of everything on
    /// screen, with a fresh one, and drops the queued events and the app's announcements. No tree
    /// is built until a service asks for a node again.
    pub fn deactivate(&mut self, app: &mut App) {
        let interval_ms = self.pacing.interval_ns() / 1_000_000;
        *self = A11y::default();
        self.set_interval_ms(interval_ms);
        app.set_accessibility_active(false);
    }

    /// Replaces the adapter, with its copy of the screen, for a wipe. Unlike [`A11y::deactivate`]
    /// this keeps accessibility on, and keeps the queued events: those of the masked tree are among
    /// them.
    pub fn forget_tree(&mut self) {
        self.adapter = fresh_adapter();
        self.pacing.forget_tree();
    }

    #[cfg(test)]
    pub fn interval_ns(&self) -> i64 {
        self.pacing.interval_ns()
    }

    /// Hands the adapter the app's tree when it changed, or holds a routine change back. Call it
    /// after every call that reached the app, as a change of semantics alone draws no frame.
    ///
    /// `now_ns` is the time on the frame clock. `None` when no frame will come to send a held
    /// change, and every change then goes at once. An inactive adapter gets nothing.
    pub fn sync(&mut self, app: &mut App, px_per_dp: f32, now_ns: Option<i64>) {
        let send = self.pacing.should_send(app.accessibility_urgency(), now_ns);
        if send && app.take_accessibility_change() {
            self.send(app, px_per_dp, now_ns);
        }
    }

    /// When a held change is due on the frame clock, or `None`. The host draws a frame then. A past
    /// time means "now".
    pub fn deadline_ns(&self, app: &App) -> Option<i64> {
        self.pacing.deadline_ns(app.accessibility_urgency())
    }

    /// Hands an active adapter the app's tree now, changed or not.
    pub fn update(&mut self, app: &mut App, px_per_dp: f32) {
        let mut activation = Activation {
            app,
            px_per_dp,
            pacing: &mut self.pacing,
            #[cfg(test)]
            last: &mut self.last,
        };
        let events = self.adapter.update_if_active(|| activation.build());
        self.queue(events);
    }

    /// `createAccessibilityNodeInfo` for the host view, or null for a bad or unknown id.
    pub fn node_info<'l>(
        &mut self,
        app: &mut App,
        px_per_dp: f32,
        env: &mut Env<'l>,
        view: &JObject<'_>,
        virtual_id: i32,
    ) -> JniResult<JObject<'l>> {
        let Some(id) = self::virtual_id(virtual_id) else {
            return Ok(JObject::null());
        };
        self.query(app, px_per_dp, |adapter, activation| {
            adapter.create_accessibility_node_info(activation, env, view, id)
        })
    }

    /// `findFocus` for the host view, or null for an unknown type or no such node.
    pub fn find_focus<'l>(
        &mut self,
        app: &mut App,
        px_per_dp: f32,
        env: &mut Env<'l>,
        view: &JObject<'_>,
        focus_type: i32,
    ) -> JniResult<JObject<'l>> {
        let Some(focus_type) = self::focus_type(focus_type) else {
            return Ok(JObject::null());
        };
        self.query(app, px_per_dp, |adapter, activation| {
            adapter.find_focus(activation, env, view, focus_type)
        })
    }

    /// A service's query, with the adapter's part as `ask`.
    ///
    /// It answers from the adapter's tree as it is and sends no held change first. A service that
    /// walks the nodes after every event would otherwise cause an update per frame. Focus moves are
    /// never held, so a focus query is current.
    pub(crate) fn query<R>(
        &mut self,
        app: &mut App,
        px_per_dp: f32,
        ask: impl FnOnce(&mut Adapter, &mut dyn ActivationHandler) -> R,
    ) -> R {
        let mut activation = Activation {
            app,
            px_per_dp,
            pacing: &mut self.pacing,
            #[cfg(test)]
            last: &mut self.last,
        };
        ask(&mut self.adapter, &mut activation)
    }

    /// `performAction`: Java's answer. Sets `frame_due` when the app did something. `optimistic` is
    /// [`optimistic`] of the action's code.
    pub fn action(
        &mut self,
        app: &mut App,
        px_per_dp: f32,
        frame_due: &mut bool,
        virtual_id: i32,
        optimistic: bool,
        action: &PlatformAction,
    ) -> bool {
        self.act(
            app,
            px_per_dp,
            frame_due,
            virtual_id,
            optimistic,
            |adapter, actions, id| adapter.perform_action(actions, id, action),
        )
    }

    /// [`A11y::action`] with the adapter's part as `perform`, as only Java can make a
    /// `PlatformAction`.
    pub(crate) fn act(
        &mut self,
        app: &mut App,
        px_per_dp: f32,
        frame_due: &mut bool,
        virtual_id: i32,
        optimistic: bool,
        perform: impl FnOnce(&mut Adapter, &mut Actions<'_>, i32) -> Option<QueuedEvents>,
    ) -> bool {
        let Some(id) = self::virtual_id(virtual_id) else {
            return false;
        };
        let mut actions = Actions {
            app,
            frame_due,
            ran: None,
        };
        let adapter = &mut self.adapter;
        let performed = catch_unwind(AssertUnwindSafe(|| perform(adapter, &mut actions, id)));
        let queued = match performed {
            Ok(queued) => queued,
            Err(panic) => {
                // Undone as for a refusal, then the app's panic goes on, even if the undo panics
                // too.
                if optimistic {
                    let reverted = catch_unwind(AssertUnwindSafe(|| self.revert_text_selection()));
                    if let Err(later) = reverted {
                        drop_panic_payload(later);
                    }
                }
                resume_unwind(panic)
            }
        };
        let Actions { app, ran, .. } = actions;
        let accepted = accepted(queued.is_some(), ran);
        if accepted {
            self.queue(queued);
        } else {
            // A refused click must not say that it clicked.
            drop(queued);
            if optimistic && ran == Some(false) {
                // Raises nothing, as TalkBack never heard of the move.
                self.revert_text_selection();
            }
        }
        // At once, as a service waits for the answer.
        self.sync(app, px_per_dp, None);
        accepted
    }

    /// A hover event from touch exploration. True when the adapter took it.
    pub fn hover(
        &mut self,
        app: &mut App,
        px_per_dp: f32,
        now_ns: Option<i64>,
        action: i32,
        x: f32,
        y: f32,
    ) -> bool {
        let Some((action, x, y)) = hover(action, x, y) else {
            return false;
        };
        self.catch_up(app, px_per_dp, now_ns);
        let events = self.query(app, px_per_dp, |adapter, activation| {
            adapter.on_hover_event(activation, action, x, y)
        });
        let handled = events.is_some();
        self.queue(events);
        handled
    }

    /// Hands the adapter any held change before touch exploration reads its tree, so the finger
    /// finds what is on the screen. This starts a new interval, so a hover during a scroll costs no
    /// extra update.
    fn catch_up(&mut self, app: &mut App, px_per_dp: f32, now_ns: Option<i64>) {
        if app.take_accessibility_change() {
            self.send(app, px_per_dp, now_ns);
        }
    }

    fn send(&mut self, app: &mut App, px_per_dp: f32, now_ns: Option<i64>) {
        self.update(app, px_per_dp);
        self.pacing.sent(now_ns);
    }

    /// The events to raise, oldest first, with those of any change the last call made. Raise them
    /// after the borrow of the host has ended.
    pub fn take_events(
        &mut self,
        app: &mut App,
        px_per_dp: f32,
        now_ns: Option<i64>,
    ) -> Vec<QueuedEvents> {
        self.sync(app, px_per_dp, now_ns);
        self.pending.take()
    }

    fn revert_text_selection(&mut self) {
        #[cfg(test)]
        {
            self.reverts += 1;
        }
        self.adapter.revert_text_selection();
    }

    #[cfg(test)]
    pub(crate) fn adapter_data_sensitive(&self) -> bool {
        self.adapter.data_sensitive()
    }

    /// Wraps on overflow.
    pub(crate) fn trees_built(&self) -> u32 {
        self.pacing.trees_built()
    }

    #[cfg(test)]
    pub fn last_tree(&self) -> Option<&TreeUpdate> {
        self.last.as_ref()
    }

    fn queue(&mut self, events: Option<QueuedEvents>) {
        let Some(events) = events else {
            return;
        };
        self.pending.push(events);
    }
}

impl AccessibilitySync for A11y {
    fn sync(&mut self, app: &mut App, density: f32, now_ns: Option<i64>) {
        A11y::sync(self, app, density, now_ns);
    }

    fn update(&mut self, app: &mut App, density: f32) {
        A11y::update(self, app, density);
    }

    fn trees_built(&self) -> u32 {
        A11y::trees_built(self)
    }

    fn deadline_ns(&self, app: &App) -> Option<i64> {
        A11y::deadline_ns(self, app)
    }

    fn forget_tree(&mut self) {
        A11y::forget_tree(self);
    }
}

#[cfg(test)]
mod tests;
