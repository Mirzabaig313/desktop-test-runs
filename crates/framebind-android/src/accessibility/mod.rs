//! The accessibility bridge: AccessKit's low-level Android adapter, fed with the app's tree,
//! and TalkBack's actions carried back to the app.
//!
//! Java's values are checked here first ([`virtual_id`], [`focus_type`], [`hover`]); the JNI
//! layer in `lib.rs` relies on the same checks. Events the adapter queues are kept, not sent:
//! [`A11y::take_events`] hands them to `nativeA11yFlush`, which raises them once the host borrow
//! has ended, as raising one can call back into the view's node provider.
//!
//! The app's tree is in dp under a root that scales it to px, which covers bounds and hit
//! testing. Scroll positions have no transform: Android documents `TYPE_VIEW_SCROLLED`'s
//! values in px, so they are scaled here ([`scale_scroll`]).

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

/// `AccessibilityNodeProvider.HOST_VIEW_ID`: the view itself, the tree's root.
pub const HOST_VIEW_ID: i32 = -1;
/// `AccessibilityNodeInfo.FOCUS_INPUT`: the node with the input focus.
pub const FOCUS_INPUT: i32 = 1;
/// `AccessibilityNodeInfo.FOCUS_ACCESSIBILITY`: the node TalkBack's cursor is on.
pub const FOCUS_ACCESSIBILITY: i32 = 2;
/// `MotionEvent.ACTION_HOVER_MOVE`. The three hover actions are the only ones the adapter
/// takes: touch exploration sends a finger on the screen as hovers.
pub const ACTION_HOVER_MOVE: i32 = 7;
/// `MotionEvent.ACTION_HOVER_ENTER`: the finger came onto the view.
pub const ACTION_HOVER_ENTER: i32 = 9;
/// `MotionEvent.ACTION_HOVER_EXIT`: the finger left the view.
pub const ACTION_HOVER_EXIT: i32 = 10;

/// `id` as a virtual view id: the host view (-1) or a node (0 and up). The adapter hands out
/// ids from 0 and never frees them; anything below -1 is no id of ours.
pub fn virtual_id(id: i32) -> Option<i32> {
    (id >= HOST_VIEW_ID).then_some(id)
}

/// `focus_type` when it is one `AccessibilityNodeProvider.findFocus` knows.
pub fn focus_type(focus_type: i32) -> Option<i32> {
    matches!(focus_type, FOCUS_INPUT | FOCUS_ACCESSIBILITY).then_some(focus_type)
}

/// A hover event's values when they are a hover action at a finite point (view px).
pub fn hover(action: i32, x: f32, y: f32) -> Option<(i32, f32, f32)> {
    let known = matches!(
        action,
        ACTION_HOVER_MOVE | ACTION_HOVER_ENTER | ACTION_HOVER_EXIT
    );
    (known && x.is_finite() && y.is_finite()).then_some((action, x, y))
}

/// What Java's `performAction` answers: whether the adapter took the action (`queued`) and,
/// when it passed it on, whether the app carried it out (`ran`). The adapter handles
/// accessibility focus alone (`ran` is `None`); a click the app refused (a node that just
/// went, a scroll at its end) answers false, so TalkBack plays its "nothing happened" cue.
pub fn accepted(queued: bool, ran: Option<bool>) -> bool {
    queued && ran.unwrap_or(true)
}

/// `AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY`,
/// `ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY` and `ACTION_SET_SELECTION`.
const ACTION_NEXT_AT_MOVEMENT_GRANULARITY: i32 = 1 << 8;
const ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY: i32 = 1 << 9;
const ACTION_SET_SELECTION: i32 = 1 << 17;

/// Whether the adapter carries `action` out in its own tree before asking the app: the text
/// selection moves (TalkBack wants them to show at once). Only these need undoing when the
/// app refuses.
pub fn optimistic(action: i32) -> bool {
    matches!(
        action,
        ACTION_SET_SELECTION
            | ACTION_NEXT_AT_MOVEMENT_GRANULARITY
            | ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY
    )
}

/// The scroll properties, in dp in the app's tree.
type ScrollProp = (fn(&Node) -> Option<f64>, fn(&mut Node, f64));
const SCROLL_PROPS: [ScrollProp; 6] = [
    (Node::scroll_x, Node::set_scroll_x),
    (Node::scroll_x_min, Node::set_scroll_x_min),
    (Node::scroll_x_max, Node::set_scroll_x_max),
    (Node::scroll_y, Node::set_scroll_y),
    (Node::scroll_y_min, Node::set_scroll_y_min),
    (Node::scroll_y_max, Node::set_scroll_y_max),
];

/// Puts every node's scroll position and range in physical px. The adapter hands them to
/// `TYPE_VIEW_SCROLLED` events and `setScrollX`-style fields as they are, and Android reads
/// those as px; the root's transform scales only bounds.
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

/// The app's tree as the adapter takes it: built in full from the last paint, scroll
/// positions in px.
pub fn tree(app: &mut App, px_per_dp: f32) -> TreeUpdate {
    let mut update = app.accessibility_tree();
    scale_scroll(&mut update, px_per_dp);
    update
}

/// Hands the adapter the app's tree when TalkBack first asks for a node.
struct Activation<'a> {
    app: &'a mut App,
    px_per_dp: f32,
    pacing: &'a mut Pacing,
    /// The last tree built (tests read what the adapter was handed).
    #[cfg(test)]
    last: &'a mut Option<TreeUpdate>,
}

impl Activation<'_> {
    fn build(&mut self) -> TreeUpdate {
        self.pacing.tree_built();
        // A service is listening from now on: announcements are kept for the trees it gets.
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
        // Never `None`: the adapter would then stand in a placeholder root, on which every
        // action fails until the next update.
        Some(self.build())
    }
}

/// Carries the adapter's action requests out on the app, and remembers the answer.
pub(crate) struct Actions<'a> {
    app: &'a mut App,
    /// Set when the app did something: a frame shows it.
    frame_due: &'a mut bool,
    /// `None` until the adapter passes a request on; then whether the app carried it out.
    ran: Option<bool>,
}

impl ActionHandler for Actions<'_> {
    fn do_action(&mut self, request: ActionRequest) {
        let ran = self.app.accessibility_action(request);
        *self.frame_due |= ran;
        self.ran = Some(ran);
    }
}

/// The adapter and the events it queued for `nativeA11yFlush`. UI thread only, as the app.
///
/// Changes reach the adapter as Android's views send theirs. A
/// [routine](framebind_core::AccessibilityChange::Routine) change (a scroll, an animation, a list
/// filling in) goes out at once when the last update is an interval old, and otherwise waits
/// until it is ([`A11y::deadline_ns`]): while things move, the tree is built, diffed and
/// announced (`TYPE_WINDOW_CONTENT_CHANGED`) once per interval, not on every frame, and the
/// update at the deadline leaves the screen reader on the final state. An
/// [urgent](framebind_core::AccessibilityChange::Urgent) one (the focus, typing, a selection move, a
/// live region, an [announcement](framebind_core::announce), an action's result) never waits, and
/// takes any routine change held back along with it.
///
/// A hover (touch exploration) first sends any change held back, and the interval starts
/// again from it. Node queries (`node_info`, `find_focus`) answer from the adapter's tree as
/// it is, at most an interval old while things move (see `A11y::query`).
pub struct A11y {
    adapter: Adapter,
    /// Oldest first; raised by `nativeA11yFlush` outside any host borrow.
    pending: PendingEvents<QueuedEvents>,
    pacing: Pacing,
    /// The tree last handed to the adapter (tests read it).
    #[cfg(test)]
    last: Option<TreeUpdate>,
    /// Selection moves undone (tests count them).
    #[cfg(test)]
    reverts: u32,
}

/// A new adapter with no tree, which marks what it hands out data-sensitive.
fn fresh_adapter() -> Adapter {
    let mut adapter = Adapter::default();
    // The view is `ACCESSIBILITY_DATA_SENSITIVE_YES` (API 34+), but the adapter sends its
    // events through the view's parent, which the view's flag may not reach: the adapter
    // marks its node infos and events itself, so only real accessibility tools get them.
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
    /// Sets the interval routine changes wait for (see [`Pacing::set_interval_ms`]: 100 ms until
    /// set, one outside 0..=1 s is taken as 100 ms, 0 sends every change at once).
    pub fn set_interval_ms(&mut self, ms: i64) {
        self.pacing.set_interval_ms(ms);
    }

    /// Accessibility was turned off (`AccessibilityManager`'s state): the adapter, with its
    /// copy of everything on screen (a shown password, an open note), its id map and its
    /// unraised events, is dropped for a fresh one, data-sensitive as ever, with the same
    /// interval. The app keeps no announcement from then on and drops (wipes) those waiting
    /// or shown. No tree is built until a service asks for a node again.
    pub fn deactivate(&mut self, app: &mut App) {
        let interval_ms = self.pacing.interval_ns() / 1_000_000;
        *self = A11y::default();
        self.set_interval_ms(interval_ms);
        app.set_accessibility_active(false);
    }

    /// A wipe (the move to the background, a lock): the adapter, with its copy of everything
    /// on screen and its id map, is dropped for a fresh one, data-sensitive as ever, which
    /// builds no tree until a service asks for a node again and then gets the whole tree as it
    /// is. Unlike [`A11y::deactivate`], accessibility stays on (the app keeps its
    /// announcements), and the events already queued stay for `nativeA11yFlush`: the masked
    /// tree's events of the move to the background are among them.
    pub fn forget_tree(&mut self) {
        self.adapter = fresh_adapter();
        self.pacing.forget_tree();
    }

    /// The interval routine changes wait for, in ns.
    #[cfg(test)]
    pub fn interval_ns(&self) -> i64 {
        self.pacing.interval_ns()
    }

    /// Hands the adapter the app's tree when it changed since the last one, as the type says
    /// (see [`A11y`]): a routine change waits until an interval after the last update. Call
    /// after every call that reached the app: a change of semantics alone shows without a
    /// frame. `now_ns` is the time on the frame clock, or `None` when no frame will come to
    /// send a change that waits (no surface draws): then every change goes at once. Builds
    /// nothing while the adapter is inactive (TalkBack has asked for no node yet), and holds
    /// nothing back then either.
    pub fn sync(&mut self, app: &mut App, px_per_dp: f32, now_ns: Option<i64>) {
        let send = self.pacing.should_send(app.accessibility_urgency(), now_ns);
        if send && app.take_accessibility_change() {
            self.send(app, px_per_dp, now_ns);
        }
    }

    /// When a routine change held back (see [`A11y::sync`]) is due, on the frame clock, or
    /// `None` when none is. The host draws a frame then, whose sync sends it. A time already
    /// past means "now".
    pub fn deadline_ns(&self, app: &App) -> Option<i64> {
        self.pacing.deadline_ns(app.accessibility_urgency())
    }

    /// Hands the adapter the app's tree now, changed or not (when the adapter is active). For a
    /// change that must reach TalkBack before the next paint, if there is one.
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

    /// `createAccessibilityNodeInfo(virtual_id)` for `view` (the host view), or null for an
    /// id that is bad or unknown. Answers from the adapter's tree without sending a change
    /// held back (see `A11y::query`).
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

    /// `findFocus(focus_type)` for `view`, or null for an unknown type or no such node. Focus
    /// moves are never held back, so the answer is current (see `A11y::query`).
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

    /// A service's node query (`node_info`, `find_focus`), with the adapter's part as `ask`
    /// (tests stand in for it: the real one needs Java). It answers from the adapter's tree as
    /// it is, so from one at most an interval old while things move, as the events the service
    /// has had describe. It sends no held change first: a service that walks the nodes after
    /// every event would otherwise bring back an update per frame. A focus move is never held
    /// (it is urgent), so a focus query is always current.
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

    /// `performAction(virtual_id, action)`: Java's answer (see [`accepted`]). Sets
    /// `frame_due` when the app did something. `optimistic` is [`optimistic`] of the action's
    /// code.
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

    /// [`A11y::action`] with the adapter's part as `perform` (tests stand in for it: a
    /// `PlatformAction` comes only from Java).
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
                // The app's part panicked after a selection move showed in the adapter's
                // tree: it is undone as for a refusal, then the panic goes on. If the undo panics
                // too, its payload is dropped, and the app's panic still goes on.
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
            // Dropped, never raised: a refused click must not say it clicked.
            drop(queued);
            if optimistic && ran == Some(false) {
                // A selection move shows in the adapter's tree before the app is asked
                // (TalkBack wants it at once). The app refused, so it is undone there, raising
                // nothing: TalkBack never heard of it. Other actions change nothing in the
                // adapter, so there is nothing to undo.
                self.revert_text_selection();
            }
        }
        // What the action did goes at once (`now_ns` `None`): a service waits on its answer.
        self.sync(app, px_per_dp, None);
        accepted
    }

    /// A hover event (touch exploration): true when the adapter took it. A change held back
    /// goes first (see `A11y::catch_up`), so the finger finds what is on screen; `now_ns`
    /// is the time on the frame clock, as for [`A11y::sync`].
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
        let mut activation = Activation {
            app,
            px_per_dp,
            pacing: &mut self.pacing,
            #[cfg(test)]
            last: &mut self.last,
        };
        let events = self.adapter.on_hover_event(&mut activation, action, x, y);
        let handled = events.is_some();
        self.queue(events);
        handled
    }

    /// Hands the adapter any change held back (see [`A11y::sync`]) before touch exploration
    /// reads its tree, whether or not its interval is over, so the finger finds what is on
    /// screen, not what was up to an interval ago. Nothing is built when nothing changed. The
    /// update counts as one sent at `now_ns` (the frame clock), so the next interval starts
    /// from it: a hover in the middle of a scroll costs one update, not two. Only hovers do
    /// this (see `A11y::query` for why node queries do not).
    fn catch_up(&mut self, app: &mut App, px_per_dp: f32, now_ns: Option<i64>) {
        if app.take_accessibility_change() {
            self.send(app, px_per_dp, now_ns);
        }
    }

    /// Hands the adapter the change just taken, and notes when (see [`A11y::sync`]).
    fn send(&mut self, app: &mut App, px_per_dp: f32, now_ns: Option<i64>) {
        self.update(app, px_per_dp);
        self.pacing.sent(now_ns);
    }

    /// The events to raise, oldest first, after handing the adapter any change the last call
    /// made ([`A11y::sync`] at `now_ns`). The caller raises them once its borrow of the host
    /// has ended.
    pub fn take_events(
        &mut self,
        app: &mut App,
        px_per_dp: f32,
        now_ns: Option<i64>,
    ) -> Vec<QueuedEvents> {
        self.sync(app, px_per_dp, now_ns);
        self.pending.take()
    }

    /// Undoes the adapter's last optimistic selection move (see [`A11y::act`]).
    fn revert_text_selection(&mut self) {
        #[cfg(test)]
        {
            self.reverts += 1;
        }
        self.adapter.revert_text_selection();
    }

    /// Whether the adapter marks its node infos and events data-sensitive.
    #[cfg(test)]
    pub(crate) fn adapter_data_sensitive(&self) -> bool {
        self.adapter.data_sensitive()
    }

    /// Trees built for the adapter so far (wrapping).
    pub(crate) fn trees_built(&self) -> u32 {
        self.pacing.trees_built()
    }

    /// The tree last handed to the adapter.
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

/// The core's calls into the adapter are the adapter's own methods.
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
