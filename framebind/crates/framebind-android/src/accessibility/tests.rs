use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{
    Action, ActionData, ActionRequest, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate,
};
use framebind_core::{
    AccessibilityChange, Adjust, App, BuildCx, Dimension, EditBuffer, ElementId, Env, LayoutStyle,
    RangeValue, Semantics, Signal, Transform, Urgency, View, announce, signal,
};
use framebind_host::accessibility_pacing::MAX_PENDING;
use framebind_text::{FontCollection, TextPainter};
use framebind_widgets::{button, column, text, text_field};

use super::*;
use crate::test_support::{font, queued_events};

const SCALE: f32 = 2.0;

/// An app with one button labelled "Tap", painted at [`SCALE`], and how often it was tapped.
fn tapper() -> (App, Rc<Cell<u32>>) {
    let taps = Rc::new(Cell::new(0));
    let t = Rc::clone(&taps);
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    let mut app = App::new(painter, move || {
        move |cx: &mut BuildCx| {
            let t = Rc::clone(&t);
            column((button(|| "Tap".to_owned()).on_tap(move || t.set(t.get() + 1)),)).build(cx)
        }
    });
    app.set_viewport(400, 800, SCALE);
    app.frame(0).expect("the first frame paints");
    (app, taps)
}

fn labelled(update: &TreeUpdate, label: &str) -> NodeId {
    update
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("a node labelled {label:?}"))
}

fn click(node: NodeId) -> ActionRequest {
    ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }
}

fn some_events() -> Option<QueuedEvents> {
    Some(queued_events())
}

#[test]
fn bad_values_are_rejected() {
    for bad in [-2, -3, i32::MIN] {
        assert_eq!(virtual_id(bad), None, "virtual id {bad}");
    }
    for good in [HOST_VIEW_ID, 0, 1, i32::MAX] {
        assert_eq!(virtual_id(good), Some(good), "virtual id {good}");
    }
    for bad in [0, 3, -1, i32::MIN] {
        assert_eq!(focus_type(bad), None, "focus type {bad}");
    }
    assert_eq!(focus_type(FOCUS_INPUT), Some(FOCUS_INPUT));
    assert_eq!(focus_type(FOCUS_ACCESSIBILITY), Some(FOCUS_ACCESSIBILITY));
    for (x, y) in [
        (f32::NAN, 1.0),
        (1.0, f32::NAN),
        (f32::INFINITY, 1.0),
        (1.0, f32::NEG_INFINITY),
    ] {
        assert_eq!(hover(ACTION_HOVER_MOVE, x, y), None, "hover at {x}, {y}");
    }
    // Down, up, move, cancel and the others are touches, not hovers.
    for bad in [0, 1, 2, 3, 8, 11, -1] {
        assert_eq!(hover(bad, 1.0, 2.0), None, "motion action {bad}");
    }
    for good in [ACTION_HOVER_MOVE, ACTION_HOVER_ENTER, ACTION_HOVER_EXIT] {
        assert_eq!(hover(good, 1.0, 2.0), Some((good, 1.0, 2.0)));
    }

    // Through the bridge: a rejected hover does nothing, not even start the adapter.
    let (mut app, _) = tapper();
    let mut a11y = A11y::default();
    assert!(!a11y.hover(&mut app, SCALE, None, ACTION_HOVER_ENTER, f32::NAN, 10.0));
    assert!(!a11y.hover(&mut app, SCALE, None, 3, 10.0, 10.0));
    assert_eq!(a11y.trees_built(), 0, "the adapter is still inactive");
    assert!(a11y.take_events(&mut app, SCALE, None).is_empty());
    // A rejected virtual id never reaches the adapter.
    let mut due = false;
    assert!(!a11y.act(&mut app, SCALE, &mut due, -2, false, |_, _, _| {
        panic!("a bad id reaches the adapter")
    }));
}

#[test]
fn initial_tree_comes_from_the_app() {
    let (mut app, _) = tapper();
    let expected = tree(&mut app, SCALE);
    let mut pacing = Pacing::default();
    let mut last = None;
    let initial = Activation {
        app: &mut app,
        px_per_dp: SCALE,
        pacing: &mut pacing,
        last: &mut last,
    }
    .request_initial_tree()
    .expect("the app always has a tree");
    assert_eq!(pacing.trees_built(), 1);
    assert_eq!(initial, expected);
    assert_eq!(initial.tree.as_ref().map(|t| t.root), Some(NodeId(0)));
    labelled(&initial, "Tap");

    // A hover on the button starts the adapter, which asks for exactly that tree.
    let mut a11y = A11y::default();
    assert!(a11y.hover(&mut app, SCALE, None, ACTION_HOVER_ENTER, 40.0, 40.0));
    assert_eq!(a11y.trees_built(), 1);
    assert_eq!(
        a11y.take_events(&mut app, SCALE, None).len(),
        1,
        "the hover's events"
    );
}

#[test]
fn action_handler_reaches_app_and_schedules_frame() {
    let (mut app, taps) = tapper();
    let tap = labelled(&app.accessibility_tree(), "Tap");
    let mut frame_due = false;
    let mut actions = Actions {
        app: &mut app,
        frame_due: &mut frame_due,
        ran: None,
    };
    actions.do_action(click(tap));
    assert_eq!(actions.ran, Some(true));
    assert_eq!(taps.get(), 1);
    assert!(frame_due, "a frame shows what the click changed");

    // An id the app never handed out is refused, and wants no frame.
    let mut frame_due = false;
    let mut actions = Actions {
        app: &mut app,
        frame_due: &mut frame_due,
        ran: None,
    };
    actions.do_action(click(NodeId(1 << 40)));
    assert_eq!(actions.ran, Some(false));
    assert!(!frame_due);
    assert_eq!(taps.get(), 1);
}

#[test]
fn refusals_reach_java() {
    // `performAction`'s answer from what the adapter returned and what the app said.
    assert!(!accepted(false, None), "the adapter did not know it");
    assert!(
        accepted(true, None),
        "the adapter did it alone (accessibility focus)"
    );
    assert!(accepted(true, Some(true)));
    assert!(!accepted(true, Some(false)), "the app refused");

    let (mut app, taps) = tapper();
    let tap = labelled(&app.accessibility_tree(), "Tap");
    let mut a11y = A11y::default();
    let mut due = false;

    // Unknown to the adapter.
    assert!(!a11y.act(&mut app, SCALE, &mut due, 0, false, |_, _, _| None));
    // Done by the adapter alone: its events are raised.
    assert!(a11y.act(&mut app, SCALE, &mut due, 0, false, |_, _, _| some_events()));
    assert_eq!(a11y.pending.len(), 1);
    // Refused by the app (a stale node): false, and its events (a click's
    // `EVENT_VIEW_CLICKED`) are dropped, never raised.
    assert!(!a11y.act(&mut app, SCALE, &mut due, 0, false, |_, h, _| {
        h.do_action(click(NodeId(1 << 40)));
        some_events()
    }));
    assert_eq!(a11y.pending.len(), 1, "nothing more to raise");
    assert!(!due);
    // Carried out: true, a frame, and the events.
    assert!(a11y.act(&mut app, SCALE, &mut due, 0, false, |_, h, _| {
        h.do_action(click(tap));
        some_events()
    }));
    assert_eq!(taps.get(), 1);
    assert!(due);
    assert_eq!(a11y.take_events(&mut app, SCALE, None).len(), 2);
}

#[test]
fn optimistic_actions_are_the_selection_moves() {
    // ACTION_SET_SELECTION and ACTION_NEXT/PREVIOUS_AT_MOVEMENT_GRANULARITY.
    for code in [1 << 17, 1 << 8, 1 << 9] {
        assert!(optimistic(code), "action {code}");
    }
    // Focus, click, accessibility focus and its clearing, scrolls, set progress, unknown.
    for code in [
        1,
        1 << 4,
        1 << 6,
        1 << 7,
        1 << 12,
        1 << 13,
        0x0102_003d,
        0,
        -1,
    ] {
        assert!(!optimistic(code), "action {code}");
    }
}

#[test]
fn refusals_rebuild_nothing() {
    let (mut app, _) = tapper();
    let mut a11y = A11y::default();
    // As after the host's first frame: the paint's change is taken while TalkBack is off.
    a11y.sync(&mut app, SCALE, None);
    assert!(a11y.hover(&mut app, SCALE, None, ACTION_HOVER_ENTER, 40.0, 40.0));
    drop(a11y.take_events(&mut app, SCALE, None));
    assert_eq!(a11y.trees_built(), 1);
    let mut due = false;

    // A refused selection move: undone in the adapter, with no tree built and no event.
    assert!(!a11y.act(&mut app, SCALE, &mut due, 0, true, |_, h, _| {
        h.do_action(click(NodeId(1 << 40)));
        some_events()
    }));
    assert_eq!(a11y.trees_built(), 1, "no tree for a refused selection");
    assert!(a11y.pending.is_empty(), "nothing to raise");
    // The adapter holds the app's tree: the app's tree again changes nothing.
    a11y.update(&mut app, SCALE);
    assert!(a11y.pending.is_empty(), "the adapter matches the app");

    // A refused click: nothing moved in the adapter, so nothing is sent again.
    let built = a11y.trees_built();
    assert!(!a11y.act(&mut app, SCALE, &mut due, 0, false, |_, h, _| {
        h.do_action(click(NodeId(1 << 40)));
        some_events()
    }));
    assert_eq!(a11y.trees_built(), built, "no tree for a refused click");
    assert!(a11y.take_events(&mut app, SCALE, None).is_empty());
    assert!(!due);
}

#[test]
fn a_selection_move_is_undone_when_the_app_panics() {
    let (mut app, _) = tapper();
    let mut a11y = A11y::default();
    let mut due = false;
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        a11y.act(&mut app, SCALE, &mut due, 0, true, |_, _, _| {
            panic!("the app's handler");
        })
    }));
    assert!(panicked.is_err(), "the panic goes on");
    assert_eq!(a11y.reverts, 1, "undone first");
    // Any other action's panic has nothing to undo.
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        a11y.act(&mut app, SCALE, &mut due, 0, false, |_, _, _| {
            panic!("the app's handler");
        })
    }));
    assert!(panicked.is_err());
    assert_eq!(a11y.reverts, 1);
}

#[test]
fn adapter_marks_its_nodes_and_events_data_sensitive() {
    assert!(A11y::default().adapter.data_sensitive());
}

#[test]
fn pending_events_are_bounded() {
    let (mut app, _) = tapper();
    let mut a11y = A11y::default();
    let mut due = false;
    for _ in 0..MAX_PENDING + 5 {
        assert!(a11y.act(&mut app, SCALE, &mut due, 0, false, |_, _, _| some_events()));
    }
    assert_eq!(a11y.take_events(&mut app, SCALE, None).len(), MAX_PENDING);
    assert!(
        a11y.take_events(&mut app, SCALE, None).is_empty(),
        "taken once"
    );
}

#[test]
fn scroll_positions_become_px() {
    let mut scroller = Node::new(Role::ScrollView);
    scroller.set_scroll_x(1.0);
    scroller.set_scroll_x_min(-2.0);
    scroller.set_scroll_x_max(3.0);
    scroller.set_scroll_y(4.0);
    scroller.set_scroll_y_min(0.0);
    scroller.set_scroll_y_max(100.5);
    scroller.set_bounds(accesskit::Rect::new(0.0, 0.0, 10.0, 20.0));
    let label = Node::new(Role::Label);
    let mut root = Node::new(Role::Window);
    root.set_children(vec![NodeId(1), NodeId(2)]);
    let mut update = TreeUpdate {
        nodes: vec![
            (NodeId(0), root.clone()),
            (NodeId(1), scroller),
            (NodeId(2), label.clone()),
        ],
        tree: Some(TreeInfo::new(NodeId(0))),
        tree_id: TreeId::ROOT,
        focus: NodeId(0),
    };
    scale_scroll(&mut update, 2.5);
    let s = &update.nodes[1].1;
    assert_eq!(
        [
            s.scroll_x(),
            s.scroll_x_min(),
            s.scroll_x_max(),
            s.scroll_y(),
            s.scroll_y_min(),
            s.scroll_y_max(),
        ],
        [
            Some(2.5),
            Some(-5.0),
            Some(7.5),
            Some(10.0),
            Some(0.0),
            Some(251.25)
        ]
    );
    assert_eq!(
        s.bounds(),
        Some(accesskit::Rect::new(0.0, 0.0, 10.0, 20.0)),
        "bounds stay in dp: the root's transform scales them"
    );
    assert_eq!(
        update.nodes[0].1, root,
        "nodes without a scroll are unchanged"
    );
    assert_eq!(update.nodes[2].1, label);
}

const FRAME_NS: i64 = 16_666_667;
const INTERVAL_NS: i64 = 100_000_000;

/// An app whose content moves down by `offset` dp (as a scroll or an animation moves it),
/// with a text field in it; painted once, with the adapter started.
struct Moving {
    app: App,
    a11y: A11y,
    offset: Signal<f32>,
    buffer: Signal<EditBuffer>,
    env: Env,
    field: ElementId,
}

fn moving() -> Moving {
    let out = Rc::new(Cell::new(None));
    let o = Rc::clone(&out);
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    let mut app = App::new(painter, move || {
        move |cx: &mut BuildCx| {
            let offset = signal(0.0_f32);
            let buffer = signal(EditBuffer::new(""));
            let root = cx.element();
            cx.bind_transform(root, move || Transform::translate(0.0, offset.get()));
            let label = text(|| "Moving".to_owned()).build(cx);
            let field = text_field(buffer).build(cx);
            cx.set_children(root, &[label, field]);
            o.set(Some((offset, buffer, cx.env(), field)));
            root
        }
    });
    app.set_viewport(400, 800, SCALE);
    app.frame(0).expect("the first frame paints");
    let (offset, buffer, env, field) = out.get().expect("built");
    let mut a11y = A11y::default();
    a11y.sync(&mut app, SCALE, Some(0));
    a11y.hover(&mut app, SCALE, None, ACTION_HOVER_ENTER, 20.0, 20.0);
    assert_eq!(a11y.trees_built(), 1, "started");
    drop(a11y.take_events(&mut app, SCALE, Some(0)));
    Moving {
        app,
        a11y,
        offset,
        buffer,
        env,
        field,
    }
}

impl Moving {
    /// Frame `n`, with the content moved to `n` dp first, and the sync after it.
    fn step(&mut self, n: i64) {
        self.app.update(|| self.offset.set(n as f32));
        self.app.frame(n * FRAME_NS).expect("a move paints");
        self.a11y.sync(&mut self.app, SCALE, Some(n * FRAME_NS));
    }
}

#[test]
fn a_steady_frame_builds_nothing() {
    let mut m = moving();
    for n in 1..=10 {
        assert!(m.app.frame(n * FRAME_NS).is_none(), "nothing changed");
        m.a11y.sync(&mut m.app, SCALE, Some(n * FRAME_NS));
    }
    assert_eq!(m.a11y.trees_built(), 1);
    assert_eq!(m.a11y.deadline_ns(&m.app), None);
    assert!(
        m.a11y
            .take_events(&mut m.app, SCALE, Some(10 * FRAME_NS))
            .is_empty()
    );
}

#[test]
fn motion_is_sent_once_per_interval_and_once_at_rest() {
    let mut m = moving();
    // A second of moving frames at 60 Hz.
    for n in 1..=60 {
        m.step(n);
    }
    let moving = m.a11y.trees_built() - 1;
    assert!(
        (9..=11).contains(&moving),
        "{moving} updates in a second of motion"
    );
    // The last move is owed, and due one interval after the last update.
    let deadline = m.a11y.deadline_ns(&m.app).expect("the last move is owed");
    assert!(deadline > 60 * FRAME_NS && deadline <= 60 * FRAME_NS + INTERVAL_NS);
    // Not before then, even from a call that is no frame (an event flush).
    drop(m.a11y.take_events(&mut m.app, SCALE, Some(deadline - 1)));
    assert_eq!(m.a11y.trees_built() - 1, moving);
    // At rest, the frame at the deadline sends it, and nothing is owed after.
    assert!(m.app.frame(deadline).is_none(), "nothing moves");
    m.a11y.sync(&mut m.app, SCALE, Some(deadline));
    assert_eq!(m.a11y.trees_built() - 1, moving + 1, "the final update");
    assert_eq!(m.a11y.deadline_ns(&m.app), None);
    // The screen reader ends on the true state: what a fresh build gives.
    let last = m.a11y.last_tree().expect("handed over").clone();
    assert_eq!(last, tree(&mut m.app, SCALE));
}

#[test]
fn focus_text_and_selection_go_out_at_once_mid_motion() {
    let mut m = moving();
    m.step(1);
    let built = m.a11y.trees_built();
    // The next frame's move waits: the last update was one frame ago.
    m.step(2);
    assert_eq!(m.a11y.trees_built(), built, "a move waits");
    // A focus move in the middle of the motion does not.
    let (env, field) = (m.env, m.field);
    m.app.update(|| env.focus.set(Some(field)));
    m.step(3);
    assert_eq!(m.a11y.trees_built(), built + 1, "the focus at once");
    assert!(!m.a11y.pending.is_empty(), "its events are queued");
    // Nor typing, nor a selection move, frame after frame.
    let buffer = m.buffer;
    m.app.update(|| buffer.update(|b| b.insert("a")));
    m.step(4);
    assert_eq!(m.a11y.trees_built(), built + 2, "the text at once");
    // A selection shows in the frame after its paint publishes the editor's marks: it goes
    // in that frame, though the last update was two frames ago.
    m.app.update(|| buffer.update(|b| b.select(0, 1)));
    m.step(5);
    m.step(6);
    assert_eq!(m.a11y.trees_built(), built + 3, "the selection at once");
    // The motion alone waits again.
    m.step(7);
    assert_eq!(m.a11y.trees_built(), built + 3);
    assert!(m.a11y.deadline_ns(&m.app).is_some());
}

#[test]
fn a_hover_sees_a_held_change() {
    let mut m = moving();
    // Sent at frame 1; frames 2 to 6 are held (the interval ends at frame 7).
    for n in 1..=6 {
        m.step(n);
    }
    let built = m.a11y.trees_built();
    assert!(m.a11y.deadline_ns(&m.app).is_some(), "the move is held");
    // Touch exploration reads the adapter's tree: it gets the screen as it is now.
    m.a11y.hover(
        &mut m.app,
        SCALE,
        Some(6 * FRAME_NS),
        ACTION_HOVER_MOVE,
        20.0,
        20.0,
    );
    assert_eq!(m.a11y.trees_built(), built + 1, "sent first");
    assert_eq!(m.a11y.deadline_ns(&m.app), None);
    let last = m.a11y.last_tree().expect("handed over").clone();
    assert_eq!(last, tree(&mut m.app, SCALE));
    // That update starts a new interval: frame 7 (an interval after frame 1, but one frame
    // after the hover) is held, so a hover in a scroll costs no extra update.
    m.step(7);
    assert_eq!(m.a11y.trees_built(), built + 1, "the window restarted");
    assert!(m.a11y.deadline_ns(&m.app).is_some());
    // A rejected hover still does nothing.
    m.step(8);
    m.step(9);
    let built = m.a11y.trees_built();
    assert!(
        !m.a11y
            .hover(&mut m.app, SCALE, Some(9 * FRAME_NS), 3, 20.0, 20.0)
    );
    assert_eq!(m.a11y.trees_built(), built);
    assert!(m.a11y.deadline_ns(&m.app).is_some(), "still held");
}

#[test]
fn node_queries_send_no_held_change() {
    let mut m = moving();
    m.step(1);
    m.step(2);
    drop(m.a11y.pending.take());
    let built = m.a11y.trees_built();
    let deadline = m.a11y.deadline_ns(&m.app).expect("the move is held");
    // As `node_info` and `find_focus` do, with the adapter's part stood in for.
    let asked = m.a11y.query(&mut m.app, SCALE, |_, _| "answered");
    assert_eq!(asked, "answered");
    assert_eq!(m.a11y.trees_built(), built, "nothing sent");
    assert_eq!(m.a11y.deadline_ns(&m.app), Some(deadline), "still held");
    assert!(m.a11y.pending.is_empty());
}

#[test]
fn without_a_service_or_a_clock_nothing_waits() {
    // Inactive: the change is taken, nothing is built, and nothing is owed.
    let (mut app, _) = tapper();
    let mut a11y = A11y::default();
    a11y.sync(&mut app, SCALE, Some(0));
    assert_eq!(a11y.trees_built(), 0);
    assert_eq!(a11y.deadline_ns(&app), None);
    // No clock (no surface draws, so no frame would come to send it): at once.
    let mut m = moving();
    m.step(1);
    let built = m.a11y.trees_built();
    let offset = m.offset;
    m.app.update(|| offset.set(50.0));
    m.app.frame(2 * FRAME_NS).expect("a move paints");
    m.a11y.sync(&mut m.app, SCALE, None);
    assert_eq!(m.a11y.trees_built(), built + 1);
}

#[test]
fn the_interval_comes_from_the_platform_within_bounds() {
    let mut a11y = A11y::default();
    assert_eq!(a11y.interval_ns(), INTERVAL_NS, "Android's default");
    a11y.set_interval_ms(50);
    assert_eq!(a11y.interval_ns(), 50_000_000);
    a11y.set_interval_ms(0);
    assert_eq!(a11y.interval_ns(), 0, "no throttling");
    for bad in [-1, 1_001, i64::MAX, i64::MIN] {
        a11y.set_interval_ms(bad);
        assert_eq!(a11y.interval_ns(), INTERVAL_NS, "{bad} ms is ignored");
    }
}

/// The announcements in `update`: its live nodes' ids, texts and politeness.
fn announced(update: &TreeUpdate) -> Vec<(NodeId, String, accesskit::Live)> {
    update
        .nodes
        .iter()
        .filter_map(|(id, n)| Some((*id, n.value()?.to_owned(), n.live()?)))
        .collect()
}

#[test]
fn an_announcement_is_sent_at_once_even_mid_scroll() {
    let mut m = moving();
    m.step(1);
    let built = m.a11y.trees_built();
    m.step(2);
    assert_eq!(m.a11y.trees_built(), built, "the move is held");
    assert!(m.a11y.deadline_ns(&m.app).is_some());

    // Announced by a handler in the middle of the motion: it goes on the next frame, though
    // the last update was two frames ago, and the move held back goes with it.
    m.app.update(|| announce("Copied", Urgency::Polite));
    assert_eq!(m.app.accessibility_urgency(), AccessibilityChange::Urgent);
    m.step(3);
    assert_eq!(m.a11y.trees_built(), built + 1, "at once");
    assert_eq!(m.a11y.deadline_ns(&m.app), None, "nothing held any more");
    let handed = m.a11y.last_tree().expect("handed over").clone();
    let said = announced(&handed);
    assert_eq!(said.len(), 1);
    assert_eq!(
        (said[0].1.as_str(), said[0].2),
        ("Copied", accesskit::Live::Polite)
    );
    // The screen at frame 3, with the move: what a fresh build gives (which keeps the
    // shown announcement as it is).
    assert_eq!(handed, tree(&mut m.app, SCALE));

    // The motion alone waits again.
    m.step(4);
    assert_eq!(m.a11y.trees_built(), built + 1);
    assert!(m.a11y.deadline_ns(&m.app).is_some());
    // With no frame at all (a plugin's reply, say): the flush after the call sends it,
    // with the move held since frame 4.
    m.app.update(|| announce("Failed", Urgency::Assertive));
    drop(
        m.a11y
            .take_events(&mut m.app, SCALE, Some(4 * FRAME_NS + 1)),
    );
    assert_eq!(m.a11y.trees_built(), built + 2);
    assert_eq!(m.a11y.deadline_ns(&m.app), None);
    let handed = m.a11y.last_tree().expect("handed over");
    let said: Vec<_> = announced(handed)
        .into_iter()
        .map(|(_, text, live)| (text, live))
        .collect();
    assert_eq!(
        said,
        [
            ("Copied".to_owned(), accesskit::Live::Polite),
            ("Failed".to_owned(), accesskit::Live::Assertive)
        ],
        "the first still shown"
    );

    // The motion goes on. "Copied"'s time counts from frame 4 (the first frame after its
    // hand-over); once over, its removal is a routine change, sent within one interval.
    let mut gone_at = None;
    for n in 5..=100 {
        m.step(n);
        let handed = m.a11y.last_tree().expect("handed over");
        if gone_at.is_none() && !announced(handed).iter().any(|(_, t, _)| t == "Copied") {
            gone_at = Some(n * FRAME_NS);
        }
    }
    let gone_at = gone_at.expect("removed");
    let expiry = 4 * FRAME_NS + 1_000_000_000;
    assert!(
        gone_at >= expiry && gone_at <= expiry + INTERVAL_NS + FRAME_NS,
        "removed at {gone_at} ns, expiry {expiry} ns"
    );
}

#[test]
fn an_announcement_raises_one_platform_event() {
    let (mut app, _) = tapper();
    let mut a11y = A11y::default();
    a11y.sync(&mut app, SCALE, None);
    assert!(a11y.hover(&mut app, SCALE, None, ACTION_HOVER_ENTER, 40.0, 40.0));
    drop(a11y.take_events(&mut app, SCALE, None));
    let before = a11y.last_tree().expect("the initial tree").clone();
    let built = a11y.trees_built();

    app.update(|| announce("Copied", Urgency::Polite));
    let events = a11y.take_events(&mut app, SCALE, None);
    assert_eq!(a11y.trees_built(), built + 1, "one update");
    assert_eq!(events.len(), 1, "one batch for the flush to raise");
    let after = a11y.last_tree().expect("handed over").clone();
    // What the adapter diffs: one node added, under the root, and nothing else changed.
    // Its `node_added` raises `TYPE_WINDOW_CONTENT_CHANGED` from an included node that is
    // live and has a content description (a label's value): the live-region event, one.
    let known = |id: &NodeId| before.nodes.iter().any(|(b, _)| b == id);
    let added: Vec<_> = after.nodes.iter().filter(|(id, _)| !known(id)).collect();
    assert_eq!(added.len(), 1, "one node added");
    let (id, node) = added[0];
    assert_eq!(node.role(), Role::Label);
    assert_eq!(node.value(), Some("Copied"), "its content description");
    assert_eq!(node.live(), Some(accesskit::Live::Polite));
    assert!(!node.is_hidden(), "included by the adapter's filter");
    assert_eq!(
        node.bounds(),
        Some(accesskit::Rect::ZERO),
        "nothing to touch"
    );
    for (n, old) in &before.nodes {
        let new = &after
            .nodes
            .iter()
            .find(|(a, _)| a == n)
            .expect("no node removed")
            .1;
        if *n == NodeId(0) {
            assert_eq!(new.children().last(), Some(id), "the root's last child");
            assert_eq!(new.children()[..new.children().len() - 1], *old.children());
        } else {
            assert_eq!(new, old, "{n:?} unchanged: no other event");
        }
    }

    // The same text again is a new node, so it is heard again; the first, still shown, is
    // handed over unchanged (no second event for it).
    let first = node.clone();
    app.update(|| announce("Copied", Urgency::Polite));
    drop(a11y.take_events(&mut app, SCALE, None));
    let last = a11y.last_tree().expect("handed over");
    let again = announced(last);
    assert_eq!(again.len(), 2);
    assert_eq!(again[0].0, *id, "the first kept");
    let kept = &last.nodes.iter().find(|(n, _)| n == id).expect("kept").1;
    assert_eq!(*kept, first, "unchanged");
    assert_ne!(again[1].0, *id, "a fresh node");
    assert_eq!(again[1].1, "Copied");
}

#[test]
fn announcements_are_kept_only_while_a_service_is_active() {
    let (mut app, _) = tapper();
    let mut a11y = A11y::default();
    a11y.set_interval_ms(50);
    // As after the host's first frame: the paint's change is taken while TalkBack is off.
    a11y.sync(&mut app, SCALE, None);
    // Inactive: nothing kept, nothing built.
    app.update(|| announce("Copied", Urgency::Polite));
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
    a11y.sync(&mut app, SCALE, None);
    assert_eq!(a11y.trees_built(), 0);
    // A service asks: from then on they are kept.
    assert!(a11y.hover(&mut app, SCALE, None, ACTION_HOVER_ENTER, 40.0, 40.0));
    app.update(|| announce("Copied", Urgency::Polite));
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::Urgent);
    // Accessibility goes off before it was sent: dropped with the adapter.
    a11y.deactivate(&mut app);
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
    assert_eq!(a11y.trees_built(), 0, "a fresh adapter");
    assert_eq!(a11y.interval_ns(), 50_000_000, "the interval stays");
    assert!(a11y.adapter_data_sensitive());
    assert!(a11y.take_events(&mut app, SCALE, None).is_empty());
    app.update(|| announce("Copied", Urgency::Polite));
    assert_eq!(app.accessibility_urgency(), AccessibilityChange::None);
}

/// An app with one adjustable slider labelled "Volume", 50 in 0 to 100 and read as "50%",
/// painted at [`SCALE`], and what its handler was asked.
fn slider() -> (App, Rc<RefCell<Vec<Adjust>>>) {
    let asked: Rc<RefCell<Vec<Adjust>>> = Rc::default();
    let a = Rc::clone(&asked);
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    let mut app = App::new(painter, move || {
        let a = Rc::clone(&a);
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let slider = cx.element();
            cx.bind_layout(slider, || LayoutStyle {
                width: Dimension::Dp(200.0),
                height: Dimension::Dp(40.0),
                ..LayoutStyle::default()
            });
            let a = Rc::clone(&a);
            cx.on_adjust(slider, move |adjust| a.borrow_mut().push(adjust));
            cx.bind_semantics(slider, || Semantics {
                role: framebind_core::Role::Slider,
                label: Some("Volume".to_owned()),
                value: Some("50%".to_owned()),
                range: Some(RangeValue::new(50.0, 0.0, 100.0)),
                ..Semantics::default()
            });
            cx.set_children(root, &[slider]);
            root
        }
    });
    app.set_viewport(400, 800, SCALE);
    app.frame(0).expect("the first frame paints");
    (app, asked)
}

/// The slider's node: what the adapter reads before it sends `Increment`, `Decrement` or
/// `SetValue`. Its `ACTION_SCROLL_FORWARD` and `ACTION_SCROLL_BACKWARD` become `Increment` and
/// `Decrement` with no data on a node that offers them (`adapter.rs`, `perform_action`), and
/// `ACTION_SET_PROGRESS` becomes `SetValue` with the progress as a number on a node that offers
/// it and has a numeric value (`set_progress`). The patched adapter keeps the range beside the
/// value (`vendor/accesskit_android/PATCHES.md`).
fn slider_node(app: &mut App) -> NodeId {
    let update = app.accessibility_tree();
    let id = labelled(&update, "Volume");
    let node = &update
        .nodes
        .iter()
        .find(|(n, _)| *n == id)
        .expect("just found")
        .1;
    for action in [Action::Increment, Action::Decrement, Action::SetValue] {
        assert!(node.supports_action(action), "{action:?}");
    }
    assert_eq!(node.numeric_value(), Some(50.0));
    assert_eq!(
        node.value(),
        Some("50%"),
        "the spoken value beside the range"
    );
    id
}

/// The request the adapter builds for `action` on `node` with `data`.
fn adjust_request(node: NodeId, action: Action, data: Option<ActionData>) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data,
    }
}

/// `ACTION_SET_PROGRESS`'s request: the adapter widens Java's `float` to the request's number.
fn set_progress(node: NodeId, progress: f32) -> ActionRequest {
    adjust_request(
        node,
        Action::SetValue,
        Some(ActionData::NumericValue(f64::from(progress))),
    )
}

#[test]
fn an_increment_from_the_adapter_reaches_the_app() {
    let (mut app, asked) = slider();
    let node = slider_node(&mut app);
    let mut a11y = A11y::default();
    for action in [Action::Increment, Action::Decrement] {
        let mut due = false;
        assert!(
            a11y.act(&mut app, SCALE, &mut due, 0, false, |_, h, _| {
                h.do_action(adjust_request(node, action, None));
                some_events()
            }),
            "{action:?}"
        );
        assert!(due, "a frame shows what {action:?} changed");
    }
    assert_eq!(*asked.borrow(), [Adjust::Increment, Adjust::Decrement]);
}

#[test]
fn a_set_value_from_the_adapter_is_clamped() {
    let (mut app, asked) = slider();
    let node = slider_node(&mut app);
    let mut a11y = A11y::default();
    for progress in [25.0, 150.0, -1.0, f32::MAX] {
        let mut due = false;
        assert!(a11y.act(&mut app, SCALE, &mut due, 0, false, |_, h, _| {
            h.do_action(set_progress(node, progress));
            some_events()
        }));
    }
    assert_eq!(
        *asked.borrow(),
        [
            Adjust::Set(25.0),
            Adjust::Set(100.0),
            Adjust::Set(0.0),
            Adjust::Set(100.0)
        ]
    );
}

#[test]
fn the_adapter_refuses_a_nan_set_value() {
    let (mut app, asked) = slider();
    let node = slider_node(&mut app);
    let mut a11y = A11y::default();
    // Java's `Bundle.getFloat` hands any float on: NaN and the infinities reach Rust.
    for progress in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut due = false;
        assert!(
            !a11y.act(&mut app, SCALE, &mut due, 0, false, |_, h, _| {
                h.do_action(set_progress(node, progress));
                some_events()
            }),
            "{progress}"
        );
        assert!(!due, "{progress}: no frame for a refusal");
        assert!(
            a11y.take_events(&mut app, SCALE, None).is_empty(),
            "{progress}: nothing raised"
        );
    }
    assert!(asked.borrow().is_empty());
}

/// A merged card (`BuildCx::set_merge_semantics`) reaches the adapter as one `Group` node named
/// by its texts, with no node of its own for either text. The adapter's node info for it (a
/// plain `android.view.View`, read by that name) is pinned in the vendored adapter's
/// `a_named_group_is_a_view_read_by_its_name`.
#[test]
fn a_merged_card_reaches_the_adapter_as_one_node() {
    let painter = TextPainter::with_collection(FontCollection::single(font()));
    let mut app = App::new(painter, move || {
        move |cx: &mut BuildCx| {
            let card = cx.element();
            let title = text(|| "Title".to_owned()).build(cx);
            let subtitle = text(|| "Subtitle".to_owned()).build(cx);
            cx.set_children(card, &[title, subtitle]);
            cx.set_merge_semantics(card, true);
            card
        }
    });
    app.set_viewport(400, 800, SCALE);
    app.frame(0).expect("the first frame paints");
    let mut pacing = Pacing::default();
    let mut last = None;
    let update = Activation {
        app: &mut app,
        px_per_dp: SCALE,
        pacing: &mut pacing,
        last: &mut last,
    }
    .request_initial_tree()
    .expect("the app always has a tree");
    let update = &update;
    let card = labelled(update, "Title, Subtitle");
    let (_, node) = update
        .nodes
        .iter()
        .find(|(id, _)| *id == card)
        .expect("in the tree");
    assert_eq!(node.role(), Role::Group);
    assert!(node.children().is_empty(), "the texts are in its name");
    let texts = update.nodes.iter().filter_map(|(_, n)| n.value());
    assert!(texts.into_iter().all(|v| v != "Title" && v != "Subtitle"));
}
