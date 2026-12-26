//! The app's accessibility tree in the system's terms: UIKit's on the iPhone and Mac Catalyst
//! (`uikit`), AppKit's on the native Mac (`appkit`).
//!
//! `mapping` turns AccessKit nodes into what either asks for, with no UIKit or AppKit type, and
//! runs in the Mac host's tests. The glue here, [`AppleAccessibility`], keeps the consumer tree in
//! [`Shared`], builds it when the system first asks, carries an element's action to the app
//! through a bounded queue that the next flush empties, and paces the updates as Android's wrapper
//! does. It names no UIKit or AppKit type either: the elements are an [`ElementPort`]'s, which an
//! element reaches its node from through a [`Lookup`].
//!
//! Main thread only. No `Shared` borrow is held while the app, the port or the shell's hook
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

/// The element port of this build's hosts. The Mac host's tests run off the main thread, where no
/// element is made, so they have a stand-in; the AppKit port's own are the `mac_elements` test's.
#[cfg(target_os = "ios")]
pub(crate) type PlatformPort = uikit::UikitPort;
#[cfg(all(target_os = "macos", not(test)))]
pub(crate) type PlatformPort = appkit::AppKitPort;
#[cfg(all(target_os = "macos", test))]
pub(crate) type PlatformPort = crate::test_support::FakePort;

/// How long a tree is kept with no question while the shell reports no assistive technology
/// running ([`AppleAccessibility::appear`]): a program that asked once (a tool with the
/// Accessibility permission, not VoiceOver or Switch Control) does not keep the app building
/// trees for ever. Checked on the frames that come anyway, with no timer of its own.
pub(crate) const UNASKED_TREE_LIMIT_NS: i64 = 30_000_000_000;

/// What an answer or a notification points the system at.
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

/// What a port of the platform's elements provides: UIKit's and AppKit's make and keep the elements
/// the system asks for, and the tests' port records the calls. The glue calls no method under a
/// [`Shared`] borrow.
pub(crate) trait ElementPort {
    /// An element, as the element map keeps it.
    type Element;

    /// What becomes of the controls inside a leaf.
    const NESTED: NestedControls;

    /// Whether the platform is told that a control has a new value.
    const TELLS_VALUES: bool;

    /// Whether a focus move after a dropped tree is posted about the view. Only AppKit asks
    /// `accessibilityFocusedUIElement`, so UIKit's port answers false and is told nothing.
    const TELLS_FOCUS_AFTER_DROP: bool;

    /// Whether the object at `address` is a view the elements can hang under.
    ///
    /// # Safety
    /// `address` points to a live Objective-C object for the call.
    unsafe fn is_view(address: NonNull<c_void>) -> bool;

    /// Hands the port the state its elements read.
    fn install(&mut self, shared: Weak<Shared<Self::Element>>);

    /// The view's top-level elements, for UIKit's `accessibilityElements` and AppKit's
    /// `accessibilityChildren`.
    fn elements(&mut self) -> *mut c_void;

    /// The element for `target`, for a hit test or the focus.
    fn element(&mut self, target: Target) -> *mut c_void;

    /// Drops whatever the port keeps besides the map (the map is dropped by the glue).
    fn forget(&mut self);

    /// Takes the elements that left the map, after its borrow, and drops them; a platform that is
    /// told of an element's end is told here. It runs inside the caller's guard of the host, so a
    /// question asked from it answers null.
    fn retire(gone: impl Iterator<Item = Self::Element>) {
        gone.for_each(drop);
    }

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
/// No tree is built until the system asks ([`AppleAccessibility::elements`],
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
    /// The shell's last report: an assistive technology runs ([`Self::appear`]).
    assistive: bool,
    /// The system asked a question since the last frame's sync, which stamps it.
    asked: bool,
    /// The frame time of the last question, while a tree is held.
    last_asked_ns: Option<i64>,
    /// A tree was dropped while accessibility was on and none is held since: a focus move is
    /// told about the view, and the focus question builds. A program that follows the keyboard
    /// focus (Zoom, Full Keyboard Access) is not among the ones the shell reports, so with no
    /// tree it would ask nothing and the focus would stop being followed.
    dropped: bool,
    /// The app's focus when the tree was dropped, or when a move was last told.
    told_focus: Option<ElementId>,
    /// The app's focus at the last sync, kept where focus moves are told (AppKit) so a tree
    /// forgotten ([`AccessibilitySync::forget_tree`], which has no app to read) starts from the
    /// focus the screen showed, and the first move after it is told even with no frame between.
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

    /// Keeps the host view's address and the shell's hook, and takes the action queue's room.
    /// A second attach is refused.
    pub(crate) fn attach(&mut self, view: NonNull<c_void>, hook: Hook) -> bool {
        self.shared.attach(view, hook)
    }

    /// The view's elements, for the system's question of its children: builds the whole tree
    /// first when none is held. Null before attach.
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

    /// The system's hit test at a point in the view's points, from its top left: the element
    /// there, the view for a root that is itself an element, or null for nothing, a point that is
    /// not a number, or no attach.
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
        // The scale the held tree was built with: a density changed since moves no frame of it.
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

    /// The element the app's focus is on, for AppKit's `accessibilityFocusedUIElement`: the view
    /// for a focus on nothing. It builds a tree only after one was dropped: null before the first
    /// question for the view's elements, before attach and for a focused node that is no element.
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

    /// The shell's reading of the assistive technologies: one started (`running`) while no
    /// tree is held asks the flush to build it; all stopped while accessibility is on asks it
    /// to turn off. Before attach it does nothing.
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
        self.dropped = false;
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

    /// Drops the tree, the elements and the queued actions.
    fn drop_tree(&mut self) {
        self.port.forget();
        P::retire(self.shared.drop_tree().into_values());
        self.shared.clear_actions();
    }

    /// Drops a tree no assistive technology keeps and nothing asked about for
    /// [`UNASKED_TREE_LIMIT_NS`]. A question has no time of its own, so the frame after it
    /// stamps it: an app with no frames is never dropped early.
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

    /// Accessibility turned off: everything is dropped, the notifications waiting too, and the
    /// app keeps no announcement. The interval stays.
    fn deactivate(&mut self, app: &mut App) {
        self.drop_tree();
        self.pacing.forget_tree();
        self.pending = PendingEvents::default();
        self.active = false;
        app.set_accessibility_active(false);
        self.dropped = true;
        self.told_focus = app.focused_element();
    }

    /// After a drop, a move of the app's focus is posted as a focus change about the view, so a
    /// program that follows the focus asks the focus question, which builds the tree again.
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

    /// The move to the background or a lock: the tree, the elements and the queued actions go;
    /// the notifications waiting stay, and accessibility stays on, so the next question builds
    /// the tree again. While accessibility is on this is a drop as after 30 s: a focus move is
    /// told and the focus question builds, so Zoom and Full Keyboard Access follow the focus
    /// after a hide and show or a lock.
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

/// An assistive technology's request for `action` on `node`.
fn request(node: NodeId, action: Action) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }
}

/// The element at `point_px`, in the root's pixels, as the platform's answer: the root is the
/// view.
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

/// `change` with its focus resolved to an element ([`focus_reader`]). A node that nothing reads
/// out and is no element itself, or one the tree lacks, gives a layout change with no element.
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
