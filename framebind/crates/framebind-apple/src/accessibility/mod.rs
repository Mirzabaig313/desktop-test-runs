//! The app's accessibility tree in UIKit's terms on the iPhone and Mac Catalyst.
//!
//! `mapping` turns AccessKit nodes into what UIKit asks for, with no UIKit type, and runs in the
//! Mac host's tests. The glue here, [`AppleAccessibility`], keeps the consumer tree in
//! [`Shared`], builds it when UIKit first asks, carries an element's action to the app through
//! a bounded queue that the next flush empties, and paces the updates as Android's wrapper
//! does. It names no UIKit type either: the elements are an [`ElementPort`]'s.
//!
//! Main thread only. No `Shared` borrow is held while the app, the port or the shell's hook
//! runs.

#![cfg_attr(
    not(any(test, target_os = "ios")),
    expect(
        dead_code,
        unused_imports,
        reason = "the native Mac's library has no element port, so nothing calls the glue there"
    )
)]

mod mapping;
mod shared;
#[cfg(target_os = "ios")]
mod uikit;

#[cfg(test)]
mod tests;

use std::ffi::c_void;
use std::fmt;
use std::iter::successors;
use std::ptr::{NonNull, null_mut};
use std::rc::{Rc, Weak};

use accesskit::{Action, ActionRequest, NodeId, Point, TreeId, TreeUpdate};
use accesskit_consumer::{Tree, common_filter};
use framebind_core::App;
use framebind_host::accessibility_pacing::{Pacing, PendingEvents};
use framebind_host::host::AccessibilitySync;

pub(crate) use mapping::ElementRule;
use mapping::{LayoutChange, NotificationPlan, PlanBuilder, node_at};
#[cfg(test)]
pub(crate) use mapping::{element_children, label};
pub(crate) use shared::{Hook, Shared};
#[cfg(target_os = "ios")]
pub(crate) use uikit::{UikitPort, is_view};

/// What an answer or a notification points UIKit at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// The host view, which stands for the root.
    View,
    /// The element of this node.
    Element(NodeId),
}

/// The layout notification of a [`Posting`], with the app's focus resolved to an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    None,
    /// The layout changed, with no element to move to.
    Changed,
    /// The layout changed and the app's focus is on this target.
    Focus(Target),
}

/// One tree update's notifications, waiting to be posted.
pub(crate) struct Posting {
    plan: NotificationPlan,
    layout: Layout,
}

impl Posting {
    /// The mapping's plan: its announcements and the ids that left.
    pub(crate) fn plan(&self) -> &NotificationPlan {
        &self.plan
    }

    /// The plan's layout change, its focus resolved to an element.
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

/// What a port of the platform's elements provides: a UIKit port makes and keeps the elements
/// UIKit asks for, and the tests' port records the calls. The glue calls no method under a
/// [`Shared`] borrow.
pub(crate) trait ElementPort {
    /// An element, as the element map keeps it.
    type Element;

    /// Hands the port the state its elements read.
    fn install(&mut self, shared: Weak<Shared<Self::Element>>);

    /// The view's top-level elements, for UIKit's `accessibilityElements`.
    fn elements(&mut self) -> *mut c_void;

    /// The element for `target`, for UIKit's hit test.
    fn hit_test(&mut self, target: Target) -> *mut c_void;

    /// Drops whatever the port keeps besides the map (the map is dropped by the glue).
    fn forget(&mut self);

    /// Posts one update's notifications. [`Flushed::post`] calls it, so the caller of the flush
    /// must post only after its guard of the host is gone.
    fn post(shared: &Rc<Shared<Self::Element>>, posting: &Posting);
}

/// What a flush did, and the notifications it took for the caller to post once its guard is
/// gone.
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

/// What the tests read.
#[cfg(test)]
impl<P: ElementPort> Flushed<P> {
    /// An action ran: a frame shows what it did.
    pub(crate) fn frame_wanted(&self) -> bool {
        self.shared.frame_wanted()
    }

    /// A question was running: nothing ran, and the flush is retried when it ends.
    pub(crate) fn busy(&self) -> bool {
        self.busy
    }

    /// How many updates' notifications wait to be posted.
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

/// The Apple host's accessibility adapter, over an element port.
///
/// No tree is built until UIKit asks ([`AppleAccessibility::elements`],
/// [`AppleAccessibility::hit_test`]) or the shell reports an assistive technology
/// ([`AppleAccessibility::appear`]). From then on each change of the app's tree is paced by
/// [`Pacing`] and diffed by the consumer, whose plan waits in [`PendingEvents`] until a flush
/// hands it to the caller.
pub(crate) struct AppleAccessibility<P: ElementPort> {
    port: P,
    shared: Rc<Shared<P::Element>>,
    pacing: Pacing,
    pending: PendingEvents<Posting>,
    /// The time of the last frame's sync, which the flush's sync paces by.
    last_now_ns: Option<i64>,
    /// The app keeps announcements: a tree was built and accessibility is not turned off.
    active: bool,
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
        }
    }

    /// Keeps the host view's address and the shell's hook, and takes the action queue's room.
    /// A second attach is refused.
    pub(crate) fn attach(&mut self, view: NonNull<c_void>, hook: Hook) -> bool {
        self.shared.attach(view, hook)
    }

    /// UIKit's `accessibilityElements` of the view: builds the whole tree first when none is
    /// held. Null before attach.
    pub(crate) fn elements(&mut self, app: &mut App, density: f32) -> *mut c_void {
        if !self.shared.is_attached() {
            return null_mut();
        }
        let shared = Rc::clone(&self.shared);
        let _question = shared.question();
        self.build_if_absent(app, density);
        self.port.elements()
    }

    /// UIKit's hit test at a point in the view's points: the element there, the view for a root
    /// that is itself an element, or null for nothing, a point that is not a number, or no
    /// attach.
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
        self.build_if_absent(app, density);
        let scale = f64::from(density);
        let point = Point::new(x_pt * scale, y_pt * scale);
        match shared.read_tree(|tree| target_at(tree, point)).flatten() {
            Some(target) => self.port.hit_test(target),
            None => null_mut(),
        }
    }

    /// The shell's reading of the assistive technologies: one started (`running`) while no
    /// tree is held asks the flush to build it; all stopped while accessibility is on asks it
    /// to turn off. Before attach it does nothing.
    pub(crate) fn appear(&mut self, running: bool) {
        if !self.shared.is_attached() {
            return;
        }
        let held = self.shared.has_tree();
        if running && !held {
            self.shared.ask_activation(true);
        } else if !running && (self.active || held) {
            self.shared.ask_activation(false);
        } else {
            // Running with the tree held, or nothing on: a turn-off or an activation asked
            // for earlier and not flushed is dropped.
            self.shared.take_activation();
        }
    }

    /// Whether an action of the last flush wants a frame; false once asked. The caller asks after
    /// a flush, outside the guard that catches a panic of it: an action that panics wants a
    /// frame, and so do the ones that ran before it.
    pub(crate) fn take_frame_wanted(&self) -> bool {
        self.shared.take_frame_wanted()
    }

    /// Runs what the elements queued. While a question runs it answers busy and runs nothing.
    /// Otherwise it takes the activation asked for, runs the queued actions in order, syncs,
    /// and hands over the notifications waiting. Before attach it does nothing and hands over
    /// nothing.
    pub(crate) fn flush(&mut self, app: &mut App, density: f32) -> Flushed<P> {
        let shared = Rc::clone(&self.shared);
        // The answer is about this flush: one nobody asked for after the last is not its own.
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
        // The flush runs after every call and frame, so it paces by the last frame's time:
        // `None` would send every routine change at once. Two costs: `Pacing::sent` notes that
        // stale time, so the next interval starts early; and an action's result goes with it,
        // where Android's action path syncs with `None`.
        self.send_if_due(app, density, self.last_now_ns);
        Flushed {
            busy: false,
            shared,
            postings: self.pending.take(),
        }
    }

    /// The state the elements share.
    #[cfg(test)]
    pub(crate) fn shared(&self) -> &Rc<Shared<P::Element>> {
        &self.shared
    }

    /// Runs the actions queued when the flush began, one at a time, with no borrow held while
    /// the app runs one. A panic of one leaves the rest queued, for the flush it asks for.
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

    /// Builds the whole tree when none is held, and turns accessibility on in the app first, so
    /// announcements are kept for it.
    fn build_if_absent(&mut self, app: &mut App, density: f32) {
        // A borrowed tree is left alone, and the app is not touched: the next question builds.
        if self.shared.is_tree_borrowed() || self.shared.has_tree() {
            return;
        }
        app.set_accessibility_active(true);
        self.active = true;
        // The whole tree is the change waiting, when the last paint is current: taken, so the
        // next sync does not hand the consumer the same tree again.
        app.take_accessibility_change();
        let update = app.accessibility_tree();
        let Some(mut slot) = self.shared.tree_mut() else {
            return;
        };
        // Focused: with an unfocused host the consumer reports no focus and no focus move.
        *slot = Some(Tree::new(update, true));
        drop(slot);
        self.shared.set_scale(f64::from(density));
        self.pacing.tree_built();
    }

    /// Hands the consumer the app's tree when the pacing lets a change go and one is there.
    fn send_if_due(&mut self, app: &mut App, density: f32, now_ns: Option<i64>) {
        // A borrowed tree takes no update: the change is left for the next sync.
        if self.shared.is_tree_borrowed() {
            return;
        }
        let send = self.pacing.should_send(app.accessibility_urgency(), now_ns);
        if send && app.take_accessibility_change() {
            AccessibilitySync::update(self, app, density);
            self.pacing.sent(now_ns);
        }
    }

    /// Diffs `update` into the tree, drops the elements of the nodes that left, and keeps the
    /// plan when it holds anything.
    fn apply(&mut self, update: TreeUpdate, density: f32) {
        let mut builder = PlanBuilder::new(self.shared.platform_focus());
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
        self.shared.drop_elements(plan.removed());
        let layout = self
            .shared
            .read_tree(|tree| layout_of(tree, plan.layout_change()))
            .unwrap_or(Layout::Changed);
        self.pending.push(Posting { plan, layout });
    }

    /// Drops the tree, the elements and the queued actions.
    fn drop_tree(&mut self) {
        self.port.forget();
        self.shared.drop_tree();
        self.shared.clear_actions();
    }

    /// Accessibility turned off: everything is dropped, the notifications waiting too, and the
    /// app keeps no announcement. The interval stays.
    fn deactivate(&mut self, app: &mut App) {
        self.drop_tree();
        self.pacing.forget_tree();
        self.pending = PendingEvents::default();
        self.active = false;
        app.set_accessibility_active(false);
    }
}

impl<P: ElementPort> AccessibilitySync for AppleAccessibility<P> {
    fn sync(&mut self, app: &mut App, density: f32, now_ns: Option<i64>) {
        self.last_now_ns = now_ns;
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

    /// The move to the background or a lock: the tree, the elements and the queued actions go;
    /// the notifications waiting stay, and accessibility stays on, so the next question builds
    /// the tree again.
    fn forget_tree(&mut self) {
        self.drop_tree();
        self.pacing.forget_tree();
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
            .finish()
    }
}

/// An assistive technology's request for `action` on `node`.
fn request(node: NodeId, action: Action) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }
}

/// The element at `point_px`, in the root's pixels, as UIKit's answer: the root is the view.
fn target_at(tree: &Tree, point_px: Point) -> Option<Target> {
    node_at(tree.state().root(), point_px).map(|node| target_of(node.is_root(), node.locate().0))
}

fn target_of(is_root: bool, id: NodeId) -> Target {
    if is_root {
        Target::View
    } else {
        Target::Element(id)
    }
}

/// `change` with its focus resolved to an element: the outermost leaf among the node and its
/// filtered ancestors, as a hit finds one. A node with no such leaf (a container) or one the
/// tree lacks gives a layout change with no element.
fn layout_of(tree: &Tree, change: LayoutChange) -> Layout {
    let id = match change {
        LayoutChange::None => return Layout::None,
        LayoutChange::Layout => return Layout::Changed,
        LayoutChange::Focus(id) => id,
    };
    let Some(node) = tree.state().node_by_tree_local_id(id, TreeId::ROOT) else {
        return Layout::Changed;
    };
    successors(Some(node), |node| node.filtered_parent(&common_filter))
        .filter(|node| ElementRule::of(node) == ElementRule::Leaf)
        .last()
        .map_or(Layout::Changed, |leaf| {
            Layout::Focus(target_of(leaf.is_root(), leaf.locate().0))
        })
}
