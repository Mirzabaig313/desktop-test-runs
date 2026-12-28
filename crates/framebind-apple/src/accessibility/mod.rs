//! The app's accessibility tree in the system's terms: UIKit's on the iPhone and Mac Catalyst
//! (`uikit`), AppKit's on the native Mac (`appkit`). `mapping` turns AccessKit nodes into what
//! either asks for. [`AppleAccessibility`] builds the tree when the system first asks, keeps it up
//! to date and brings the elements' actions to the app.
//!
//! Main thread only. No borrow of [`Shared`] is held while the app, the port or the shell's hook
//! runs.

#[cfg(target_os = "macos")]
#[cfg_attr(
    test,
    expect(
        dead_code,
        reason = "the Mac host's tests run their own element port: they are off the main thread"
    )
)]
mod appkit;
mod lookup;
mod mapping;
mod shared;
#[cfg(target_os = "ios")]
mod uikit;

#[cfg(test)]
mod tests;

use std::ffi::c_void;
use std::fmt;
use std::ptr::{NonNull, null_mut};
use std::rc::{Rc, Weak};

use accesskit::{Action, ActionRequest, NodeId, Point, TreeId, TreeUpdate};
use accesskit_consumer::{NodeRef, Tree};
use framebind_core::{App, ElementId};
use framebind_host::accessibility_pacing::{Pacing, PendingEvents};
use framebind_host::host::AccessibilitySync;

pub(crate) use lookup::Lookup;
pub(crate) use mapping::NestedControls;
#[cfg(test)]
pub(crate) use mapping::{ElementRule, element_children, label};
use mapping::{LayoutChange, NotificationPlan, PlanBuilder, focus_reader, node_at};
pub(crate) use shared::{Hook, Shared};

/// The elements of this build. The Mac host's tests run off the main thread, where AppKit makes
/// none, and use a stand-in. The test `mac_elements` covers the real ones.
#[cfg(target_os = "ios")]
pub(crate) type PlatformPort = uikit::UikitPort;
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) type PlatformPort = appkit::AppKitPort;
#[cfg(all(target_os = "macos", test))]
pub(crate) type PlatformPort = crate::test_support::FakePort;

/// How long a tree is kept without a question while no assistive technology runs. Without the limit
/// a tool with the Accessibility permission that asked once would keep the app building trees.
/// Checked on the frames that come anyway.
pub(crate) const UNASKED_TREE_LIMIT_NS: i64 = 30_000_000_000;

/// What an answer or a notification points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// The host view, which stands for the root.
    View,
    /// The element of this node.
    Element(NodeId),
}

/// The layout notification of a [`Posting`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    None,
    /// With no element to move to.
    Changed,
    /// The app's focus is on this target.
    Focus(Target),
}

/// One tree update's notifications, waiting to be posted.
pub(crate) struct Posting {
    plan: NotificationPlan,
    layout: Layout,
}

impl Posting {
    pub(crate) fn plan(&self) -> &NotificationPlan {
        &self.plan
    }

    pub(crate) fn layout(&self) -> Layout {
        self.layout
    }
}

impl fmt::Debug for Posting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Posting")
            .field("plan", &self.plan)
            .field("layout", &self.layout)
            .finish()
    }
}

/// What a platform's elements provide. No method is called under a [`Shared`] borrow.
pub(crate) trait ElementPort {
    type Element;

    /// Where the controls inside a leaf go.
    const NESTED: NestedControls;

    /// Whether the platform is told that a control has a new value.
    const TELLS_VALUES: bool;

    /// Whether a focus move after a dropped tree is posted about the view. Only AppKit asks for the
    /// focused element.
    const TELLS_FOCUS_AFTER_DROP: bool;

    /// Whether the object at `address` is a view the elements can hang under.
    ///
    /// # Safety
    /// `address` points to a live Objective-C object for the call.
    unsafe fn is_view(address: NonNull<c_void>) -> bool;

    fn install(&mut self, shared: Weak<Shared<Self::Element>>);

    /// The view's top-level elements.
    fn elements(&mut self) -> *mut c_void;

    fn element(&mut self, target: Target) -> *mut c_void;

    /// Drops what the port keeps besides the element map.
    fn forget(&mut self);

    /// Drops the elements that left the map, after its borrow. A platform that is told of an
    /// element's end is told here. The host is still held, so a question asked from here answers
    /// null.
    fn retire(gone: impl Iterator<Item = Self::Element>) {
        gone.for_each(drop);
    }

    /// Posts one update's notifications, with no guard of the host held.
    fn post(shared: &Rc<Shared<Self::Element>>, posting: &Posting);
}

/// What a flush did. The caller posts the notifications once its guard of the host is gone.
pub(crate) struct Flushed<P: ElementPort> {
    busy: bool,
    shared: Rc<Shared<P::Element>>,
    postings: Vec<Posting>,
}

impl<P: ElementPort> Flushed<P> {
    /// Posts the notifications, oldest first.
    pub(crate) fn post(self) {
        for posting in &self.postings {
            P::post(&self.shared, posting);
        }
    }
}

#[cfg(test)]
impl<P: ElementPort> Flushed<P> {
    pub(crate) fn frame_wanted(&self) -> bool {
        self.shared.frame_wanted()
    }

    pub(crate) fn busy(&self) -> bool {
        self.busy
    }

    pub(crate) fn postings(&self) -> usize {
        self.postings.len()
    }
}

impl<P: ElementPort> fmt::Debug for Flushed<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Flushed")
            .field("busy", &self.busy)
            .field("postings", &self.postings.len())
            .finish()
    }
}

/// The Apple host's accessibility adapter.
///
/// No tree is built until the system asks for elements or the shell reports an assistive
/// technology. From then on [`Pacing`] paces the updates, and their notifications wait in
/// [`PendingEvents`] for a flush.
pub(crate) struct AppleAccessibility<P: ElementPort> {
    port: P,
    shared: Rc<Shared<P::Element>>,
    pacing: Pacing,
    pending: PendingEvents<Posting>,
    /// The time of the last frame's sync.
    last_now_ns: Option<i64>,
    /// The app keeps announcements: a tree was built and accessibility was not turned off since.
    active: bool,
    /// The shell reports an assistive technology ([`Self::appear`]).
    assistive: bool,
    /// The system asked a question since the last frame's sync.
    asked: bool,
    last_asked_ns: Option<i64>,
    /// A tree was dropped while accessibility was on, and none is held since. A program that
    /// follows the keyboard focus, such as Zoom or Full Keyboard Access, is not reported by the
    /// shell and would ask nothing more. So focus moves are told about the view, and the focus
    /// question builds a tree.
    dropped: bool,
    /// The app's focus when the tree was dropped or when a move was last told.
    told_focus: Option<ElementId>,
    /// The app's focus at the last sync, for [`AccessibilitySync::forget_tree`], which has no app
    /// to ask.
    synced_focus: Option<ElementId>,
}

impl<P: ElementPort> AppleAccessibility<P> {
    pub(crate) fn new(mut port: P) -> AppleAccessibility<P> {
        let shared = Rc::new(Shared::default());
        port.install(Rc::downgrade(&shared));
        AppleAccessibility {
            port,
            shared,
            pacing: Pacing::default(),
            pending: PendingEvents::default(),
            last_now_ns: None,
            active: false,
            assistive: false,
            asked: false,
            last_asked_ns: None,
            dropped: false,
            told_focus: None,
            synced_focus: None,
        }
    }

    /// Keeps the view's address and the shell's hook. False for a second attach.
    pub(crate) fn attach(&mut self, view: NonNull<c_void>, hook: Hook) -> bool {
        self.shared.attach(view, hook)
    }

    /// The view's elements. Builds the tree when none is held. Null before attach.
    pub(crate) fn elements(&mut self, app: &mut App, density: f32) -> *mut c_void {
        if !self.shared.is_attached() {
            return null_mut();
        }
        let shared = Rc::clone(&self.shared);
        let _question = shared.question();
        self.asked = true;
        self.build_if_absent(app, density);
        self.port.elements()
    }

    /// The element at a point in the view's points, from its top left, or the view for a root that
    /// is itself an element. Null for no element, a point that is not finite, and before attach.
    pub(crate) fn hit_test(
        &mut self,
        app: &mut App,
        density: f32,
        x_pt: f64,
        y_pt: f64,
    ) -> *mut c_void {
        if !(x_pt.is_finite() && y_pt.is_finite()) || !self.shared.is_attached() {
            return null_mut();
        }
        let shared = Rc::clone(&self.shared);
        let _question = shared.question();
        self.asked = true;
        self.build_if_absent(app, density);
        // The held tree's own scale: a density that changed since moves no frame of it.
        let scale = shared.scale();
        let point = Point::new(x_pt * scale, y_pt * scale);
        match shared
            .read_tree(|tree| target_at(tree, point, P::NESTED))
            .flatten()
        {
            Some(target) => self.port.element(target),
            None => null_mut(),
        }
    }

    /// The element with the app's focus, or the view when nothing has it. Builds a tree only after
    /// one was dropped. Null without a tree and for a focused node that is no element.
    pub(crate) fn focused(&mut self, app: &mut App, density: f32) -> *mut c_void {
        self.asked = true;
        let shared = Rc::clone(&self.shared);
        let _question = shared.question();
        if self.dropped && shared.is_attached() {
            self.build_if_absent(app, density);
        }
        let target = shared.read_tree(|tree| match tree.state().focus() {
            Some(node) if !node.is_root() => {
                focus_reader(&node, P::NESTED).map(|reader| target_of(&reader))
            }
            _ => Some(Target::View),
        });
        match target.flatten() {
            Some(target) => self.port.element(target),
            None => null_mut(),
        }
    }

    /// Whether an assistive technology runs. Asks for the flush that builds the tree or drops it.
    /// Does nothing before attach.
    pub(crate) fn appear(&mut self, running: bool) {
        if !self.shared.is_attached() {
            return;
        }
        self.assistive = running;
        let held = self.shared.has_tree();
        if running && !held {
            self.shared.ask_activation(true);
        } else if !running && (self.active || held) {
            self.shared.ask_activation(false);
        } else {
            // Nothing to change. Drops an earlier request that was not flushed.
            self.shared.take_activation();
        }
    }

    /// Whether an action of the last flush wants a frame. Asked outside the guard that catches a
    /// panic of the flush, since an action that panicked wants one too.
    pub(crate) fn take_frame_wanted(&self) -> bool {
        self.shared.take_frame_wanted()
    }

    /// Builds or drops the tree as asked, runs the queued actions in order, syncs and hands over
    /// the notifications. While a question runs it does nothing and is retried when the question
    /// ends.
    pub(crate) fn flush(&mut self, app: &mut App, density: f32) -> Flushed<P> {
        let shared = Rc::clone(&self.shared);
        // Left by an earlier flush whose caller did not ask.
        shared.take_frame_wanted();
        if !shared.is_attached() {
            return Flushed {
                busy: false,
                shared,
                postings: Vec::new(),
            };
        }
        if shared.is_busy() {
            shared.answer_busy();
            return Flushed {
                busy: true,
                shared,
                postings: Vec::new(),
            };
        }
        shared.begin_flush();
        match shared.take_activation() {
            Some(true) => self.build_if_absent(app, density),
            Some(false) => self.deactivate(app),
            None => {}
        }
        self.run_actions(app);
        // The flush runs after every call and frame. With `None` for the time it would send every
        // routine change at once, so it paces by the last frame.
        self.send_if_due(app, density, self.last_now_ns);
        Flushed {
            busy: false,
            shared,
            postings: self.pending.take(),
        }
    }

    #[cfg(test)]
    pub(crate) fn shared(&self) -> &Rc<Shared<P::Element>> {
        &self.shared
    }

    /// Runs the actions that are queued now, with no borrow held. After a panic the rest stays
    /// queued for the flush it asks for.
    fn run_actions(&mut self, app: &mut App) {
        let _running = self.shared.running();
        for _ in 0..self.shared.queued() {
            let Some(queued) = self.shared.pop_action() else {
                break;
            };
            self.shared
                .run_action(|| app.accessibility_action(request(queued.node, queued.action)));
        }
    }

    /// Builds the tree when none is held. Accessibility is turned on in the app first, so that it
    /// keeps announcements.
    fn build_if_absent(&mut self, app: &mut App, density: f32) {
        // While the tree is borrowed, leave it to the next question.
        if self.shared.is_tree_borrowed() || self.shared.has_tree() {
            return;
        }
        app.set_accessibility_active(true);
        self.active = true;
        // The whole tree holds the waiting change, so the next sync must not send it again.
        app.take_accessibility_change();
        let update = app.accessibility_tree();
        let Some(mut slot) = self.shared.tree_mut() else {
            return;
        };
        // Focused: for an unfocused host the consumer reports no focus moves.
        *slot = Some(Tree::new(update, true));
        drop(slot);
        self.dropped = false;
        self.shared.set_scale(f64::from(density));
        self.pacing.tree_built();
    }

    /// Hands the consumer the app's tree when there is a change and the pacing allows it.
    fn send_if_due(&mut self, app: &mut App, density: f32, now_ns: Option<i64>) {
        // A borrowed tree takes no update. The next sync sends the change.
        if self.shared.is_tree_borrowed() {
            return;
        }
        let send = self.pacing.should_send(app.accessibility_urgency(), now_ns);
        if send && app.take_accessibility_change() {
            AccessibilitySync::update(self, app, density);
            self.pacing.sent(now_ns);
        }
    }

    /// Diffs `update` into the tree, drops the elements of the nodes that left, and keeps the plan.
    fn apply(&mut self, update: TreeUpdate, density: f32) {
        let mut builder = PlanBuilder::new(self.shared.platform_focus(), P::TELLS_VALUES);
        {
            let Some(mut slot) = self.shared.tree_mut() else {
                return;
            };
            let Some(tree) = slot.as_mut() else {
                return;
            };
            tree.update_and_process_changes(update, &mut builder);
        }
        self.shared.set_scale(f64::from(density));
        self.pacing.tree_built();
        let plan = builder.finish();
        if plan.is_empty() {
            return;
        }
        P::retire(self.shared.take_elements(plan.removed()).into_iter());
        let layout = self
            .shared
            .read_tree(|tree| layout_of(tree, plan.layout_change(), P::NESTED))
            .unwrap_or(Layout::Changed);
        self.pending.push(Posting { plan, layout });
    }

    fn drop_tree(&mut self) {
        self.port.forget();
        P::retire(self.shared.drop_tree().into_values());
        self.shared.clear_actions();
    }

    /// Drops a tree that nothing asked about for [`UNASKED_TREE_LIMIT_NS`]. A question has no time
    /// of its own, so the next frame stamps it.
    fn drop_if_unasked(&mut self, app: &mut App, now_ns: i64) {
        let asked = std::mem::take(&mut self.asked);
        if self.assistive || self.shared.is_tree_borrowed() || !self.shared.has_tree() {
            self.last_asked_ns = None;
            return;
        }
        match self.last_asked_ns {
            Some(last) if !asked => {
                if now_ns.saturating_sub(last) >= UNASKED_TREE_LIMIT_NS {
                    self.last_asked_ns = None;
                    self.deactivate(app);
                }
            }
            _ => self.last_asked_ns = Some(now_ns),
        }
    }

    /// Accessibility was turned off. Drops everything, waiting notifications too.
    fn deactivate(&mut self, app: &mut App) {
        self.drop_tree();
        self.pacing.forget_tree();
        self.pending = PendingEvents::default();
        self.active = false;
        app.set_accessibility_active(false);
        self.dropped = true;
        self.told_focus = app.focused_element();
    }

    /// After a drop, posts a move of the app's focus about the view. A program that follows the
    /// focus then asks for it, which builds the tree again.
    fn tell_focus_move(&mut self, app: &App) {
        if !P::TELLS_FOCUS_AFTER_DROP {
            return;
        }
        let focus = app.focused_element();
        self.synced_focus = focus;
        if !self.dropped || self.shared.has_tree() || focus == self.told_focus {
            return;
        }
        self.told_focus = focus;
        self.pending.push(Posting {
            plan: NotificationPlan::default(),
            layout: Layout::Focus(Target::View),
        });
    }
}

impl<P: ElementPort> AccessibilitySync for AppleAccessibility<P> {
    fn sync(&mut self, app: &mut App, density: f32, now_ns: Option<i64>) {
        self.last_now_ns = now_ns;
        if let Some(now_ns) = now_ns {
            self.drop_if_unasked(app, now_ns);
        }
        self.tell_focus_move(app);
        self.send_if_due(app, density, now_ns);
    }

    /// Builds nothing while no tree is held.
    fn update(&mut self, app: &mut App, density: f32) {
        if !self.shared.is_tree_borrowed() && self.shared.has_tree() {
            let update = app.accessibility_tree();
            self.apply(update, density);
        }
    }

    fn trees_built(&self) -> u32 {
        self.pacing.trees_built()
    }

    fn deadline_ns(&self, app: &App) -> Option<i64> {
        self.pacing.deadline_ns(app.accessibility_urgency())
    }

    /// The move to the background or a lock. The waiting notifications stay and accessibility stays
    /// on, so the next question builds the tree again.
    fn forget_tree(&mut self) {
        self.drop_tree();
        self.pacing.forget_tree();
        if self.active {
            self.dropped = true;
            self.told_focus = self.synced_focus;
        }
    }
}

impl<P: ElementPort> Drop for AppleAccessibility<P> {
    fn drop(&mut self) {
        self.drop_tree();
        self.shared.detach();
    }
}

/// Counts only: the tree holds the app's text.
impl<P: ElementPort> fmt::Debug for AppleAccessibility<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleAccessibility")
            .field("shared", &self.shared)
            .field("pacing", &self.pacing)
            .field("pending", &self.pending)
            .field("active", &self.active)
            .field("assistive", &self.assistive)
            .finish()
    }
}

fn request(node: NodeId, action: Action) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }
}

/// The element at `point_px`, in the root's pixels.
fn target_at(tree: &Tree, point_px: Point, nested: NestedControls) -> Option<Target> {
    node_at(tree.state().root(), point_px, nested).map(|node| target_of(&node))
}

fn target_of(node: &NodeRef) -> Target {
    if node.is_root() {
        Target::View
    } else {
        Target::Element(node.locate().0)
    }
}

/// `change` with its focus resolved to an element. A node that is in no element gives a layout
/// change alone.
fn layout_of(tree: &Tree, change: LayoutChange, nested: NestedControls) -> Layout {
    let id = match change {
        LayoutChange::None => return Layout::None,
        LayoutChange::Layout => return Layout::Changed,
        LayoutChange::Focus(id) => id,
    };
    tree.state()
        .node_by_tree_local_id(id, TreeId::ROOT)
        .and_then(|node| focus_reader(&node, nested))
        .map_or(Layout::Changed, |reader| Layout::Focus(target_of(&reader)))
}
