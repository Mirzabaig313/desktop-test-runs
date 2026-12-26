//! The glue on the Mac host, with `FakePort` for UIKit: when a tree is built, how an element's
//! action reaches the app (the queue, the hook, `busy` and its retry), the pacing, the
//! background and the deactivation, the borrows, and the heap of each per-event path.

use std::ffi::c_void;
use std::ptr::NonNull;

use accesskit::{Action, Node, NodeId, Point, Rect, Role, TreeId, TreeInfo, TreeUpdate};
use accesskit_consumer::Tree;
use framebind_core::testing::AppCounts;
use framebind_core::{App, Key, KeyEvent, Modifiers, Urgency, announce, create_root_scope, signal};
use framebind_host::host::AccessibilitySync;
use framebind_host::testing::heap;

use super::mapping::{ElementRule, LayoutChange, frame};
use super::shared::{Hook, MAX_QUEUED_ACTIONS};
use super::{AppleAccessibility, Layout, NestedControls, Target, UNASKED_TREE_LIMIT_NS, layout_of};
use crate::test_support::{
    FRAME_NS, FakePort, QuietPort, fake_log, find_labelled, gallery_app, hook_calls, labelled,
    other_hook, reachable, test_hook,
};

/// The gallery's scale: points to pixels.
const SCALE: f32 = 2.0;

/// The gallery on Home with the glue attached to a stand-in view and the counting hook.
struct Glue {
    app: App,
    now_ns: i64,
    accessibility: AppleAccessibility<FakePort>,
}

impl Glue {
    fn new() -> Glue {
        let (app, now_ns) = gallery_app(SCALE, 1600.0);
        let mut accessibility = AppleAccessibility::new(FakePort::default());
        let hook = test_hook(accessibility.shared());
        assert!(accessibility.attach(view(), hook), "the first attach");
        Glue {
            app,
            now_ns,
            accessibility,
        }
    }

    /// A glue that UIKit has asked once: its tree is built.
    fn asked() -> Glue {
        let mut glue = Glue::new();
        assert!(!glue.ask().is_null(), "the view's elements");
        glue.settle();
        glue
    }

    /// UIKit's question for the view's elements.
    fn ask(&mut self) -> *mut c_void {
        self.accessibility.elements(&mut self.app, SCALE)
    }

    /// One frame and its sync, as `HostCore::frame` runs them.
    fn frame(&mut self) {
        self.now_ns += FRAME_NS;
        self.app.frame(self.now_ns);
        self.accessibility
            .sync(&mut self.app, SCALE, Some(self.now_ns));
    }

    /// Frames until a transition and the pacing's interval are over.
    fn settle(&mut self) {
        for _ in 0..90 {
            self.frame();
        }
    }

    /// The element labelled `text` in the glue's tree.
    fn node(&self, text: &str) -> NodeId {
        self.accessibility
            .shared()
            .read_tree(|tree| labelled(tree, text))
            .expect("the tree is free")
    }

    /// An element's action, as an element method makes it: inside a question.
    fn act(&self, node: NodeId, action: Action) -> bool {
        let shared = self.accessibility.shared();
        let _question = shared.question();
        shared.queue(node, action)
    }

    /// Whether the app keeps an announcement: true only while accessibility is on in the app.
    fn app_is_active(&mut self) -> bool {
        self.app.update(|| announce("Probe", Urgency::Polite));
        AppCounts::of(&self.app).pending_announcements > 0
    }

    /// Whether the glue's tree holds a reachable tab labelled `text`.
    fn shows_tab(&self, text: &str) -> bool {
        self.accessibility
            .shared()
            .read_tree(|tree| {
                reachable(tree).iter().any(|(id, _, label)| {
                    label.as_deref() == Some(text)
                        && tree
                            .state()
                            .node_by_tree_local_id(*id, TreeId::ROOT)
                            .is_some_and(|node| node.role() == Role::Tab)
                })
            })
            .expect("the tree is free")
    }

    /// Whether the glue's tree holds an element labelled `text`.
    fn shows(&self, text: &str) -> bool {
        self.accessibility
            .shared()
            .read_tree(|tree| find_labelled(tree, text).is_some())
            .expect("the tree is free")
    }
}

/// A stand-in for the host view's address: the glue keeps it and never reads through it.
fn view() -> NonNull<c_void> {
    NonNull::dangling()
}

#[test]
fn nothing_is_built_before_a_question() {
    let mut glue = Glue::new();
    glue.app.set_viewport(800, 1000, SCALE);
    let ops = heap::ops_here(|| glue.frame());
    assert!(ops > 0, "the frame itself lays out again");
    let now = glue.now_ns;
    let sync = heap::ops_here(|| glue.accessibility.sync(&mut glue.app, SCALE, Some(now)));
    assert_eq!(sync, 0, "an inactive sync builds nothing");
    glue.settle();
    assert_eq!(glue.accessibility.trees_built(), 0);
    assert!(!glue.accessibility.shared().has_tree());
    assert_eq!(fake_log().elements, 0);
    assert!(!glue.app_is_active());
}

#[test]
fn the_first_question_builds_the_whole_tree() {
    let mut glue = Glue::new();
    assert!(!glue.ask().is_null());
    assert_eq!(glue.accessibility.trees_built(), 1);
    assert!(glue.accessibility.shared().has_tree());
    assert!(glue.shows("Add one"), "Home's own content");
    assert!(glue.shows_tab("Lab"), "the tab bar, outside Home's page");
    assert_eq!(fake_log().elements, 1);
    assert!(glue.app_is_active());
    glue.ask();
    assert_eq!(
        glue.accessibility.trees_built(),
        1,
        "a second question builds nothing"
    );
    assert_eq!(hook_calls(), 0, "a question calls no hook");
}

#[test]
fn an_assistive_start_asks_a_flush() {
    let mut glue = Glue::new();
    glue.accessibility.appear(true);
    assert_eq!(hook_calls(), 1);
    assert!(glue.accessibility.shared().flush_scheduled());
    assert_eq!(glue.accessibility.trees_built(), 0, "the flush builds it");
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert!(!flushed.busy());
    assert_eq!(glue.accessibility.trees_built(), 1);
    assert!(glue.app_is_active());
    glue.accessibility.appear(true);
    assert_eq!(hook_calls(), 1, "an active adapter asks no second flush");
}

#[test]
fn an_element_action_only_queues_and_hooks() {
    let mut glue = Glue::asked();
    let add = glue.node("Add one");
    assert!(glue.act(add, Action::Click));
    assert_eq!(hook_calls(), 1);
    assert_eq!(glue.accessibility.shared().queued(), 1);
    assert!(!glue.shows("1"), "the app has not run it");
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert!(flushed.frame_wanted());
    assert_eq!(glue.accessibility.shared().queued(), 0);
    glue.settle();
    assert!(glue.shows("1"), "the count is 1");
}

#[test]
fn forty_actions_call_the_hook_once() {
    let glue = Glue::asked();
    let add = glue.node("Add one");
    let taken = (0..40).filter(|_| glue.act(add, Action::Click)).count();
    assert_eq!(taken, MAX_QUEUED_ACTIONS);
    assert_eq!(hook_calls(), 1);
    assert_eq!(glue.accessibility.shared().refused(), 8);
}

/// Runs `first` then `second` on Home's counter through one flush, and answers whether the
/// count shows 2 after.
fn count_after(first: &str, second: &str) -> bool {
    let mut glue = Glue::asked();
    let (a, b) = (glue.node(first), glue.node(second));
    for node in [a, b, b] {
        assert!(glue.act(node, Action::Click));
    }
    glue.accessibility.flush(&mut glue.app, SCALE);
    glue.settle();
    glue.shows("2")
}

#[test]
fn the_flush_runs_queued_actions_in_order() {
    // Add, reset, reset leaves 0; reset, add, add leaves 2.
    assert!(!count_after("Add one", "Reset"), "the reset ran last");
    assert!(count_after("Reset", "Add one"), "reset, add, add");
}

#[test]
fn a_full_queue_refuses_the_newest() {
    let mut glue = Glue::asked();
    let (add, reset) = (glue.node("Add one"), glue.node("Reset"));
    for _ in 0..MAX_QUEUED_ACTIONS - 1 {
        assert!(glue.act(add, Action::Click));
    }
    assert!(glue.act(add, Action::Click), "the last room is taken");
    assert!(!glue.act(reset, Action::Click), "the newest is refused");
    assert_eq!(hook_calls(), 1, "a refusal calls no hook");
    glue.accessibility.flush(&mut glue.app, SCALE);
    glue.settle();
    assert!(glue.shows("32"), "the reset never ran");
}

#[test]
fn a_flush_during_a_question_answers_busy() {
    let mut glue = Glue::asked();
    let add = glue.node("Add one");
    let shared = glue.accessibility.shared().clone();
    let question = shared.question();
    assert!(shared.queue(add, Action::Click));
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert!(flushed.busy());
    assert!(!flushed.frame_wanted());
    assert_eq!(shared.queued(), 1, "nothing ran");
    assert!(shared.flush_scheduled() && shared.retry_wanted());
    drop(question);
}

#[test]
fn a_busy_flush_is_retried_after_the_question() {
    let mut glue = Glue::asked();
    let add = glue.node("Add one");
    let shared = glue.accessibility.shared().clone();
    let question = shared.question();
    assert!(shared.queue(add, Action::Click));
    glue.accessibility.flush(&mut glue.app, SCALE);
    assert_eq!(hook_calls(), 1);
    drop(question);
    assert_eq!(hook_calls(), 2, "the busy answer is retried once");
    assert!(!shared.retry_wanted());
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert!(flushed.frame_wanted(), "the retry runs the action");
    assert_eq!(hook_calls(), 2);
}

#[test]
fn a_question_alone_calls_no_hook() {
    let mut glue = Glue::asked();
    glue.ask();
    {
        let shared = glue.accessibility.shared();
        let _question = shared.question();
        assert!(shared.read_elements(|map| map.len()).is_some());
    }
    assert_eq!(hook_calls(), 0);
    assert!(glue.act(glue.node("Add one"), Action::Click));
    assert_eq!(
        hook_calls(),
        1,
        "one action, one hook call, none at its end"
    );
}

#[test]
fn the_map_answers_nothing_while_borrowed() {
    let glue = Glue::asked();
    let add = glue.node("Add one");
    let shared = glue.accessibility.shared();
    {
        let _held = shared.hold_elements();
        assert!(shared.read_elements(|map| map.len()).is_none());
        assert!(!shared.insert_element(add, FakePort::element(shared, add)));
    }
    {
        let _held = shared.hold_tree();
        assert!(shared.read_tree(|_| ()).is_none());
        assert!(
            !shared.queue(add, Action::Click),
            "no tree to check the node in"
        );
    }
    assert_eq!(hook_calls(), 0);
}

#[test]
fn an_action_on_a_gone_node_is_refused() {
    let glue = Glue::new();
    let unknown = NodeId(u64::MAX - 7);
    assert!(!glue.act(unknown, Action::Click), "no tree yet");
    let glue = Glue::asked();
    assert!(!glue.act(unknown, Action::Click), "not in the tree");
    assert_eq!(glue.accessibility.shared().queued(), 0);
    assert_eq!(hook_calls(), 0);
}

#[test]
fn a_second_attach_is_refused() {
    let mut glue = Glue::asked();
    assert!(!glue.accessibility.attach(view(), other_hook()));
    assert!(glue.act(glue.node("Add one"), Action::Click));
    assert_eq!(hook_calls(), 1, "the first hook stays");
}

#[test]
fn elements_before_attach_answer_nothing() {
    let (mut app, _) = gallery_app(SCALE, 1600.0);
    let mut accessibility = AppleAccessibility::new(FakePort::default());
    assert!(accessibility.elements(&mut app, SCALE).is_null());
    assert_eq!(accessibility.trees_built(), 0, "no view, no tree");
}

#[test]
fn a_hit_before_attach_answers_nothing() {
    let (mut app, _) = gallery_app(SCALE, 1600.0);
    let mut accessibility = AppleAccessibility::new(FakePort::default());
    assert!(
        accessibility
            .hit_test(&mut app, SCALE, 10.0, 10.0)
            .is_null()
    );
    assert_eq!(accessibility.trees_built(), 0);
    assert_eq!(fake_log().targets, 0);
}

#[test]
fn an_action_before_attach_is_refused() {
    let (mut app, _) = gallery_app(SCALE, 1600.0);
    let mut accessibility = AppleAccessibility::new(FakePort::default());
    accessibility.appear(true);
    let flushed = accessibility.flush(&mut app, SCALE);
    assert!(!flushed.frame_wanted());
    // `appear` is ignored before attach, so no tree is built and the queue finds no node.
    let shared = accessibility.shared();
    let node = shared.read_tree(|tree| tree.state().root().locate().0);
    assert!(
        !shared.queue(node.unwrap_or(NodeId(1)), Action::Click),
        "no hook"
    );
    assert_eq!(shared.queued(), 0);
    assert_eq!(accessibility.trees_built(), 0, "no view, no tree");
    assert!(!accessibility.shared().has_tree());
    app.update(|| announce("Probe", Urgency::Polite));
    let pending = AppCounts::of(&app).pending_announcements;
    assert_eq!(pending, 0, "the app's accessibility stays off");
}

#[test]
fn off_then_on_keeps_the_tree() {
    let mut glue = Glue::asked();
    let built = glue.accessibility.trees_built();
    glue.app.update(|| announce("Kept", Urgency::Polite));
    glue.frame();
    glue.accessibility.appear(false);
    glue.accessibility.appear(true);
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert!(
        glue.accessibility.shared().has_tree(),
        "VoiceOver still runs"
    );
    assert!(flushed.postings() > 0, "the announcement is kept");
    assert!(glue.accessibility.trees_built() > built);
    assert!(glue.app_is_active());
}

#[test]
fn a_borrowed_tree_keeps_the_change() {
    let mut glue = Glue::asked();
    let add = glue.node("Add one");
    assert!(
        glue.app
            .accessibility_action(super::request(add, Action::Click))
    );
    glue.now_ns += FRAME_NS;
    glue.app.frame(glue.now_ns);
    let built = glue.accessibility.trees_built();
    let now = glue.now_ns;
    let shared = glue.accessibility.shared().clone();
    {
        let _held = shared.hold_tree();
        glue.accessibility.sync(&mut glue.app, SCALE, Some(now));
    }
    assert_eq!(glue.accessibility.trees_built(), built, "nothing went");
    glue.accessibility.sync(&mut glue.app, SCALE, Some(now));
    assert_eq!(
        glue.accessibility.trees_built(),
        built + 1,
        "the change waited"
    );
    assert!(glue.shows("1"));
}

#[test]
fn deactivation_keeps_the_tree_count() {
    let mut glue = Glue::asked();
    let built = glue.accessibility.trees_built();
    glue.accessibility.appear(false);
    glue.accessibility.flush(&mut glue.app, SCALE);
    assert_eq!(glue.accessibility.trees_built(), built);
    assert!(!glue.ask().is_null());
    assert_eq!(glue.accessibility.trees_built(), built + 1);
}

#[test]
fn a_non_finite_hit_is_refused() {
    let mut glue = Glue::new();
    for (x, y) in [
        (f64::NAN, 1.0),
        (1.0, f64::INFINITY),
        (f64::NEG_INFINITY, 0.0),
    ] {
        let found = glue.accessibility.hit_test(&mut glue.app, SCALE, x, y);
        assert!(found.is_null());
    }
    assert_eq!(glue.accessibility.trees_built(), 0);
    assert_eq!(fake_log().targets, 0);
}

#[test]
fn a_hit_in_points_finds_the_element() {
    let mut glue = Glue::asked();
    let add = glue.node("Add one");
    let [x, y, w, h] = glue
        .accessibility
        .shared()
        .read_tree(|tree| {
            let node = tree
                .state()
                .node_by_tree_local_id(add, TreeId::ROOT)
                .expect("in the tree");
            match frame(&node, f64::from(SCALE)) {
                super::mapping::Frame::Rect(rect) => rect,
                other => panic!("a rect: {other:?}"),
            }
        })
        .expect("the tree is free");
    let found = glue
        .accessibility
        .hit_test(&mut glue.app, SCALE, x + w / 2.0, y + h / 2.0);
    assert!(!found.is_null());
    assert_eq!(fake_log().last_target, Some(Target::Element(add)));
}

#[test]
fn a_hit_uses_the_scale_the_tree_was_built_with() {
    let mut glue = Glue::asked();
    let add = glue.node("Add one");
    let [x, y, w, h] = glue
        .accessibility
        .shared()
        .read_tree(|tree| {
            let node = tree
                .state()
                .node_by_tree_local_id(add, TreeId::ROOT)
                .expect("in the tree");
            match frame(&node, f64::from(SCALE)) {
                super::mapping::Frame::Rect(rect) => rect,
                other => panic!("a rect: {other:?}"),
            }
        })
        .expect("the tree is free");
    // The density changed and no sync has rebuilt the tree's frames yet.
    let found = glue
        .accessibility
        .hit_test(&mut glue.app, SCALE * 2.0, x + w / 2.0, y + h / 2.0);
    assert!(!found.is_null());
    assert_eq!(fake_log().last_target, Some(Target::Element(add)));
}

/// Frames for `seconds`, with a question each `every` seconds when one is given.
fn frames_for(glue: &mut Glue, seconds: i64, every: Option<i64>) {
    let frames = seconds * 1_000_000_000 / FRAME_NS;
    let every = every.map(|s| s * 1_000_000_000 / FRAME_NS);
    for n in 1..=frames {
        if every.is_some_and(|e| n % e == 0) {
            glue.ask();
        }
        glue.frame();
    }
}

#[test]
fn an_unasked_tree_with_no_assistive_technology_is_dropped() {
    let mut glue = Glue::asked();
    const { assert!(UNASKED_TREE_LIMIT_NS == 30_000_000_000) };
    // The question was stamped by the first of `asked`'s 90 frames, 1.5 s ago.
    frames_for(&mut glue, 28, None);
    assert!(glue.accessibility.shared().has_tree(), "kept before 30 s");
    frames_for(&mut glue, 1, None);
    assert!(
        !glue.accessibility.shared().has_tree(),
        "dropped after 30 s"
    );
    assert!(!glue.app_is_active());
    assert!(!glue.ask().is_null(), "the next question builds again");
    assert!(glue.accessibility.shared().has_tree());
}

/// Tab, as the keyboard sends it.
fn tab(glue: &mut Glue) {
    let moved = glue
        .app
        .key_event(KeyEvent::new(Key::Tab, Modifiers::default()));
    assert!(moved, "Tab moves the focus");
    glue.frame();
}

#[test]
fn after_a_drop_a_move_is_told() {
    let mut glue = Glue::asked();
    frames_for(&mut glue, 30, None);
    assert!(!glue.accessibility.shared().has_tree(), "dropped");
    let posts = fake_log().posts;
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    assert_eq!(fake_log().posts, posts, "no move, nothing told");
    tab(&mut glue);
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    assert_eq!(fake_log().posts, posts + 1, "the move is told");
    assert_eq!(fake_log().last_layout, Some(Layout::Focus(Target::View)));
    assert!(
        !glue.accessibility.shared().has_tree(),
        "telling builds nothing"
    );
    assert!(!glue.accessibility.focused(&mut glue.app, SCALE).is_null());
    assert!(
        glue.accessibility.shared().has_tree(),
        "the focus question after a drop builds"
    );
}

#[test]
fn a_focus_move_after_a_hide_is_told() {
    let mut glue = Glue::asked();
    glue.accessibility.forget_tree();
    glue.frame();
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    let posts = fake_log().posts;
    tab(&mut glue);
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    assert_eq!(fake_log().posts, posts + 1, "the move is told");
    assert_eq!(fake_log().last_layout, Some(Layout::Focus(Target::View)));
    assert!(!glue.accessibility.focused(&mut glue.app, SCALE).is_null());
    assert!(
        glue.accessibility.shared().has_tree(),
        "the focus question after a hide builds"
    );
}

#[test]
fn the_first_move_after_a_lock_is_told() {
    let mut glue = Glue::asked();
    glue.accessibility.forget_tree();
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    let posts = fake_log().posts;
    tab(&mut glue);
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    assert_eq!(fake_log().posts, posts + 1, "no frame came between");
}

#[test]
fn a_lock_starts_from_the_focus_shown() {
    let mut glue = Glue::asked();
    tab(&mut glue);
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    let posts = fake_log().posts;
    glue.accessibility.forget_tree();
    glue.frame();
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    assert_eq!(fake_log().posts, posts, "no move, nothing told");
}

#[test]
fn uikit_is_not_told_after_a_drop() {
    let (mut app, mut now_ns) = gallery_app(SCALE, 1600.0);
    let mut accessibility = AppleAccessibility::new(QuietPort::default());
    let hook = test_hook(accessibility.shared());
    assert!(accessibility.attach(view(), hook));
    assert!(!accessibility.elements(&mut app, SCALE).is_null());
    let mut frame = |app: &mut App, accessibility: &mut AppleAccessibility<QuietPort>| {
        now_ns += FRAME_NS;
        app.frame(now_ns);
        accessibility.sync(app, SCALE, Some(now_ns));
    };
    for _ in 0..32 * 1_000_000_000 / FRAME_NS {
        frame(&mut app, &mut accessibility);
    }
    assert!(!accessibility.shared().has_tree(), "dropped");
    accessibility.flush(&mut app, SCALE).post();
    let posts = fake_log().posts;
    assert!(app.key_event(KeyEvent::new(Key::Tab, Modifiers::default())));
    frame(&mut app, &mut accessibility);
    accessibility.flush(&mut app, SCALE).post();
    assert_eq!(fake_log().posts, posts, "the iPhone is told nothing");
}

#[test]
fn a_focus_move_before_any_tree_is_not_told() {
    let mut glue = Glue::new();
    glue.settle();
    let posts = fake_log().posts;
    tab(&mut glue);
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    assert_eq!(fake_log().posts, posts);
    assert!(glue.accessibility.focused(&mut glue.app, SCALE).is_null());
    assert!(!glue.accessibility.shared().has_tree(), "Decision 4 holds");
}

#[test]
fn a_tree_asked_about_is_kept() {
    let mut glue = Glue::asked();
    frames_for(&mut glue, 60, Some(10));
    assert!(glue.accessibility.shared().has_tree());
}

#[test]
fn a_tree_is_kept_while_an_assistive_technology_runs() {
    let mut glue = Glue::asked();
    glue.accessibility.appear(true);
    frames_for(&mut glue, 60, None);
    assert!(glue.accessibility.shared().has_tree());
}

#[test]
fn routine_changes_wait_for_the_interval() {
    let mut glue = Glue::asked();
    let built = glue.accessibility.trees_built();
    glue.app.set_viewport(800, 3000, SCALE);
    glue.frame();
    assert_eq!(
        glue.accessibility.trees_built(),
        built + 1,
        "the first goes at once"
    );
    let sent = glue.now_ns;
    glue.app.set_viewport(800, 3100, SCALE);
    glue.frame();
    assert_eq!(
        glue.accessibility.trees_built(),
        built + 1,
        "the next waits"
    );
    let deadline = glue.accessibility.deadline_ns(&glue.app);
    assert_eq!(deadline, Some(sent + 100_000_000));
    glue.settle();
    assert_eq!(glue.accessibility.trees_built(), built + 2);
}

#[test]
fn urgent_changes_go_at_once() {
    let mut glue = Glue::asked();
    glue.app.set_viewport(800, 3000, SCALE);
    glue.frame();
    let built = glue.accessibility.trees_built();
    assert!(glue.act(glue.node("Add one"), Action::Click));
    glue.accessibility.flush(&mut glue.app, SCALE);
    glue.frame();
    assert_eq!(glue.accessibility.trees_built(), built + 1);
    assert!(glue.shows("1"));
}

/// Opens the List page through its Home row, as an element's click does, and settles.
fn open_list(glue: &mut Glue) {
    assert!(glue.act(glue.node("List"), Action::Click));
    glue.accessibility.flush(&mut glue.app, SCALE);
    glue.settle();
}

#[test]
fn background_forgets_the_tree() {
    let mut glue = Glue::asked();
    open_list(&mut glue);
    assert!(glue.act(glue.node("Back"), Action::Click));
    let before = fake_log().forgets;
    glue.accessibility.forget_tree();
    let shared = glue.accessibility.shared();
    assert_eq!(fake_log().forgets, before + 1);
    assert!(!shared.has_tree());
    assert_eq!(shared.read_elements(|map| map.len()), Some(0));
    assert_eq!(shared.queued(), 0, "the queue is emptied");
    assert!(glue.app_is_active(), "accessibility stays on");
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert!(!flushed.frame_wanted(), "the queued Back did not run");
    assert!(flushed.postings() > 0, "the plan is kept");
    assert!(!glue.ask().is_null(), "a question builds again");
    assert!(glue.accessibility.shared().has_tree());
}

#[test]
fn deactivation_drops_the_tree_and_turns_off() {
    let mut glue = Glue::asked();
    open_list(&mut glue);
    glue.accessibility.appear(false);
    assert_eq!(hook_calls(), 2, "the List click's and the deactivation's");
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert_eq!(flushed.postings(), 0, "nothing is posted once off");
    let shared = glue.accessibility.shared();
    assert!(!shared.has_tree());
    assert_eq!(shared.read_elements(|map| map.len()), Some(0));
    assert!(!glue.app_is_active());
    glue.settle();
    assert!(
        !glue.accessibility.shared().has_tree(),
        "frames build nothing"
    );
}

#[test]
fn removed_elements_drop_after_the_borrow() {
    let mut glue = Glue::asked();
    let add = glue.node("Add one");
    open_list(&mut glue);
    let log = fake_log();
    assert!(log.drops > 0, "Home's elements left");
    assert_eq!(log.drops_under_borrow, 0);
    let held = glue
        .accessibility
        .shared()
        .read_elements(|map| map.contains_key(&add));
    assert_eq!(held, Some(false));
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    assert!(fake_log().removed > 0, "the plans list them for the port");
}

#[test]
fn a_plan_is_posted_by_its_caller() {
    let mut glue = Glue::asked();
    open_list(&mut glue);
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    let count = flushed.postings();
    assert!(count > 0);
    assert_eq!(fake_log().posts, 0, "the flush posts nothing itself");
    flushed.post();
    let log = fake_log();
    assert_eq!(log.posts, count);
    assert_eq!(log.posts_under_borrow, 0);
    let again = glue.accessibility.flush(&mut glue.app, SCALE);
    assert_eq!(again.postings(), 0, "each plan is posted once");
}

/// A window holding a leaf button with a label child, and a group holding two buttons.
fn focus_tree() -> Tree {
    let bounds = Rect::new(0.0, 0.0, 100.0, 40.0);
    let mut root = Node::new(Role::Window);
    root.set_bounds(Rect::new(0.0, 0.0, 200.0, 200.0));
    root.set_children(vec![NodeId(1), NodeId(3)]);
    let mut leaf = Node::new(Role::Button);
    leaf.add_action(Action::Click);
    leaf.set_bounds(bounds);
    leaf.set_children(vec![NodeId(2)]);
    let mut text = Node::new(Role::Label);
    text.set_value("Inside");
    text.set_bounds(bounds);
    let mut group = Node::new(Role::Group);
    group.set_bounds(bounds);
    group.set_children(vec![NodeId(4), NodeId(5)]);
    let button = |name: &str| {
        let mut node = Node::new(Role::Button);
        node.set_label(name);
        node.add_action(Action::Click);
        node.set_bounds(bounds);
        node
    };
    let update = TreeUpdate {
        nodes: vec![
            (NodeId(0), root),
            (NodeId(1), leaf),
            (NodeId(2), text),
            (NodeId(3), group),
            (NodeId(4), button("A")),
            (NodeId(5), button("B")),
        ],
        tree: Some(TreeInfo::new(NodeId(0))),
        tree_id: TreeId::ROOT,
        focus: NodeId(0),
    };
    Tree::new(update, true)
}

#[test]
fn a_focus_resolves_to_its_outermost_leaf() {
    let tree = focus_tree();
    let with = |id| {
        let node = tree.state().node_by_tree_local_id(NodeId(id), TreeId::ROOT);
        ElementRule::of(&node.expect("in the tree"))
    };
    assert_eq!(with(3), ElementRule::Container);
    let focus = |id| {
        layout_of(
            &tree,
            LayoutChange::Focus(NodeId(id)),
            NestedControls::Folded,
        )
    };
    assert_eq!(focus(1), Layout::Focus(Target::Element(NodeId(1))));
    assert_eq!(
        focus(2),
        Layout::Focus(Target::Element(NodeId(1))),
        "a leaf's child"
    );
    assert_eq!(focus(3), Layout::Changed, "a container has no element");
    assert_eq!(focus(99), Layout::Changed, "a node the tree lacks");
    assert_eq!(
        layout_of(&tree, LayoutChange::Layout, NestedControls::Folded),
        Layout::Changed
    );
    assert_eq!(
        layout_of(&tree, LayoutChange::None, NestedControls::Folded),
        Layout::None
    );
}

#[test]
fn a_leaf_root_is_the_view() {
    let mut root = Node::new(Role::Button);
    root.add_action(Action::Click);
    root.set_bounds(Rect::new(0.0, 0.0, 10.0, 10.0));
    let tree = Tree::new(
        TreeUpdate {
            nodes: vec![(NodeId(0), root)],
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(0),
        },
        true,
    );
    let focus = layout_of(
        &tree,
        LayoutChange::Focus(NodeId(0)),
        NestedControls::Folded,
    );
    assert_eq!(focus, Layout::Focus(Target::View));
    let hit = super::target_at(&tree, Point::new(5.0, 5.0), NestedControls::Folded);
    assert_eq!(hit, Some(Target::View));
}

#[test]
fn an_empty_flush_allocates_nothing() {
    let mut glue = Glue::asked();
    let mut flushed = None;
    let ops = heap::ops_here(|| flushed = Some(glue.accessibility.flush(&mut glue.app, SCALE)));
    assert_eq!(ops, 0);
    let flushed = flushed.expect("flushed");
    assert!(!flushed.frame_wanted() && !flushed.busy());
}

#[test]
fn an_unchanged_sync_allocates_nothing() {
    let mut glue = Glue::asked();
    let built = glue.accessibility.trees_built();
    glue.now_ns += FRAME_NS;
    let now = glue.now_ns;
    let ops = heap::ops_here(|| glue.accessibility.sync(&mut glue.app, SCALE, Some(now)));
    assert_eq!(ops, 0);
    assert_eq!(glue.accessibility.trees_built(), built);
}

#[test]
fn queueing_an_action_allocates_nothing() {
    let glue = Glue::asked();
    let add = glue.node("Add one");
    let shared = glue.accessibility.shared();
    let mut taken = false;
    let ops = heap::ops_here(|| taken = shared.queue(add, Action::Click));
    assert!(taken);
    assert_eq!(ops, 0);
}

#[test]
fn a_changed_sync_counts_its_heap() {
    let mut glue = Glue::asked();
    glue.app.update(warm_arena);
    let add = glue.node("Add one");
    assert!(
        glue.app
            .accessibility_action(super::request(add, Action::Click))
    );
    glue.now_ns += FRAME_NS;
    glue.app.frame(glue.now_ns);
    let built = glue.accessibility.trees_built();
    let now = glue.now_ns;
    let ops = heap::ops_here(|| glue.accessibility.sync(&mut glue.app, SCALE, Some(now)));
    assert_eq!(
        glue.accessibility.trees_built(),
        built + 1,
        "the label changed"
    );
    assert_eq!(ops, CHANGED_SYNC_OPS);
}

/// Nodes [`warm_arena`] makes and frees: far more than the gallery's Home holds.
const WARM_NODES: usize = 4_096;

/// Grows the app's reactive arena by [`WARM_NODES`] and frees them again: their slots stay, so the
/// measured sync takes free slots and never pays for the arena's amortized growth, whichever tests
/// ran before it in the process.
fn warm_arena() {
    let scope = create_root_scope();
    scope.run(|| {
        (0..WARM_NODES).for_each(|_| {
            signal(0u8);
        })
    });
    scope.dispose();
}

/// The heap operations of a sync after one label changed on Home, recorded on the first run:
/// 386, then 390 since Home has a tree for each layout (2026-12-14: the layout's box and its
/// keyed binding are four more nodes the consumer reads), then 401 since Home lists a tenth page
/// (2026-12-16: the Lists row's nodes, which the consumer reads too), then 412 since Home lists an
/// eleventh page (2026-12-19: the Desktop row's nodes). 416 since the test warms the reactive arena
/// first (2026-12-23): the count read 412 or 416 by which tests ran before it in the process (the
/// arena's amortized growth fell in the measured sync or not), and reads 416 alone and in the whole
/// crate's run with the arena warmed. 427 since Home lists a twelfth page (2026-12-25, corrected
/// 2026-12-26: the Images row's nodes, 11 as for each page before; 416 still held at the last commit
/// before that page).
const CHANGED_SYNC_OPS: u64 = 427;

#[test]
fn a_flushed_action_counts_its_heap() {
    let mut glue = Glue::asked();
    assert!(glue.act(glue.node("Add one"), Action::Click));
    let mut flushed = None;
    let ops = heap::ops_here(|| flushed = Some(glue.accessibility.flush(&mut glue.app, SCALE)));
    assert!(flushed.expect("flushed").frame_wanted());
    assert_eq!(ops, FLUSHED_ACTION_OPS);
}

/// The heap operations of a flush that runs one queued click, recorded on the first run (34
/// before effect and memo reruns kept their lists' room, 2026-12-17, then 16 before a set
/// reused its box, 2026-12-18).
const FLUSHED_ACTION_OPS: u64 = 12;

#[test]
fn a_flushed_action_settles_to_rest() {
    let mut glue = Glue::asked();
    assert!(glue.act(glue.node("Add one"), Action::Click));
    assert!(
        glue.accessibility
            .flush(&mut glue.app, SCALE)
            .frame_wanted()
    );
    glue.settle();
    glue.accessibility.flush(&mut glue.app, SCALE).post();
    let built = glue.accessibility.trees_built();
    glue.now_ns += FRAME_NS;
    assert!(glue.app.frame(glue.now_ns).is_none(), "no frame draws");
    assert_eq!(glue.accessibility.deadline_ns(&glue.app), None);
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert!(!flushed.frame_wanted());
    assert_eq!(flushed.postings(), 0);
    glue.settle();
    assert_eq!(
        glue.accessibility.trees_built(),
        built,
        "nothing is built at rest"
    );
}

#[test]
fn the_debug_output_holds_counts_only() {
    let mut glue = Glue::asked();
    glue.app
        .update(|| announce("Secret words", Urgency::Polite));
    glue.frame();
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    assert!(
        flushed.postings() > 0,
        "the announcement waits to be posted"
    );
    let printed = [
        format!("{:?}", glue.accessibility),
        format!("{:?}", glue.accessibility.shared()),
        format!("{flushed:?}"),
    ];
    for text in &printed {
        for word in ["Secret", "Add one", "Counter", "List"] {
            assert!(!text.contains(word), "{word:?} printed");
        }
    }
    assert!(printed[2].contains("postings: 1"), "{}", printed[2]);
}

/// The hook's type is what the shell passes: a C function and its context.
#[test]
fn a_hook_runs_its_function_with_its_context() {
    extern "C" fn mark(context: *mut c_void) {
        assert_eq!(context as usize, 7);
        MARKED.with(|m| m.set(m.get() + 1));
    }
    thread_local! {
        static MARKED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    Hook::new(mark, std::ptr::without_provenance_mut(7)).run();
    assert_eq!(MARKED.with(std::cell::Cell::get), 1);
}

#[test]
fn elements_read_the_view_and_the_scale() {
    let glue = Glue::asked();
    let shared = glue.accessibility.shared();
    assert_eq!(shared.view(), Some(view()));
    assert_eq!(shared.scale(), f64::from(SCALE));
    drop(glue);
    let (mut app, _) = gallery_app(SCALE, 800.0);
    let mut accessibility = AppleAccessibility::new(FakePort::default());
    let shared = accessibility.shared().clone();
    assert!(accessibility.attach(view(), test_hook(&shared)));
    accessibility.elements(&mut app, SCALE);
    drop(accessibility);
    assert_eq!(shared.view(), None, "the view is forgotten with the glue");
    assert!(!shared.queue(NodeId(1), Action::Click));
}

#[test]
fn the_platform_focus_moves_need_no_notice() {
    let mut glue = Glue::asked();
    let add = glue.node("Add one");
    glue.accessibility.shared().set_platform_focus(Some(add));
    assert!(
        glue.app
            .accessibility_action(super::request(add, Action::Focus))
    );
    glue.frame();
    let flushed = glue.accessibility.flush(&mut glue.app, SCALE);
    flushed.post();
    assert_ne!(
        fake_log().last_layout,
        Some(Layout::Focus(Target::Element(add))),
        "UIKit's focus is there already"
    );
}

#[test]
fn an_appear_before_attach_is_ignored() {
    let (mut app, _) = gallery_app(SCALE, 1600.0);
    let mut accessibility = AppleAccessibility::new(FakePort::default());
    accessibility.appear(true);
    let hook = test_hook(accessibility.shared());
    assert!(accessibility.attach(view(), hook));
    accessibility.flush(&mut app, SCALE);
    assert_eq!(
        accessibility.trees_built(),
        0,
        "nothing asked since the attach"
    );
    assert_eq!(hook_calls(), 0);
}

#[test]
fn a_flush_before_attach_runs_nothing() {
    let (mut app, _) = gallery_app(SCALE, 1600.0);
    let mut accessibility = AppleAccessibility::new(FakePort::default());
    accessibility.shared().ask_activation(true);
    accessibility.flush(&mut app, SCALE);
    assert_eq!(accessibility.trees_built(), 0);
    assert!(!accessibility.shared().has_tree());
    app.update(|| announce("Probe", Urgency::Polite));
    assert_eq!(
        AppCounts::of(&app).pending_announcements,
        0,
        "the app stays off"
    );
    assert_eq!(
        accessibility.shared().take_activation(),
        Some(true),
        "still asked"
    );
}

#[test]
fn a_queue_before_attach_is_refused() {
    let (mut app, _) = gallery_app(SCALE, 1600.0);
    let accessibility = AppleAccessibility::new(FakePort::default());
    let shared = accessibility.shared();
    *shared.tree_mut().expect("free") = Some(Tree::new(app.accessibility_tree(), true));
    let root = shared
        .read_tree(|tree| tree.state().root().locate().0)
        .expect("the tree is in");
    assert!(!shared.queue(root, Action::Click));
    assert_eq!(shared.queued(), 0);
    assert_eq!(hook_calls(), 0);
}

#[test]
fn a_question_on_a_borrowed_tree_builds_nothing() {
    let mut glue = Glue::new();
    let shared = glue.accessibility.shared().clone();
    {
        let _held = shared.hold_tree();
        assert!(!glue.ask().is_null(), "the port still answers");
    }
    assert_eq!(glue.accessibility.trees_built(), 0);
    assert!(!glue.app_is_active(), "the app was not turned on");
    glue.ask();
    assert_eq!(
        glue.accessibility.trees_built(),
        1,
        "the next question builds"
    );
}
