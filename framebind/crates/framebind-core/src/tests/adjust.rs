//! The adjustable element ([`BuildCx::on_adjust`]): a service's Increment, Decrement and
//! SetValue, and the adjustable keys, which come after the claimed keys.

use std::cell::RefCell;
use std::rc::Rc;

use accesskit::{Action, ActionData, ActionRequest, NodeId, ScrollUnit, TreeId};

use super::claimed_keys::field;
use super::{FRAME_NS, painter, sized, slot, take};
use crate::{
    Adjust, App, BuildCx, ElementId, Env, FocusHandle, InputKind, Key, KeyEvent, Modifiers,
    RangeValue, Role, Scope, Semantics, Signal, create_scope, signal,
};

const NONE: Modifiers = Modifiers {
    shift: false,
    ctrl: false,
    alt: false,
    meta: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};

/// What each adjustable element's handler was asked, in order, under the element's name.
type Log = Rc<RefCell<Vec<(&'static str, Adjust)>>>;

/// The signals and ids [`build`] hands out of the root closure.
#[derive(Clone, Copy)]
struct Handles {
    env: Env,
    /// `slider`'s range (its value is written by its handler on a `Set`), its
    /// `Semantics::disabled`, its enabled value and its `Semantics::hidden`.
    range: Signal<Option<RangeValue>>,
    disabled: Signal<bool>,
    enabled: Signal<bool>,
    hidden: Signal<bool>,
    /// Whether `claimed`'s key claim takes the keys it is asked.
    takes: Signal<bool>,
    /// The scope that holds `removable`.
    scope: Scope,
    /// Bound to `slider`.
    handle: FocusHandle,
    ids: [ElementId; 8],
}

struct Built {
    app: App,
    /// The time of the last frame, in frames: each frame drawn here comes later.
    frames: i64,
    log: Log,
    claims: Rc<RefCell<Vec<Key>>>,
    h: Handles,
    /// A tappable box, then the adjustable `slider` (no click), then another tappable box.
    before: ElementId,
    slider: ElementId,
    after: ElementId,
    /// A focus group of an adjustable `member` and a tappable `member2`.
    member: ElementId,
    member2: ElementId,
    /// Adjustable, with a key claim that takes what `takes` says.
    claimed: ElementId,
    /// Adjustable, inside `scope`.
    removable: ElementId,
    /// A progress indicator with a range and no adjust handler.
    meter: ElementId,
}

fn tappable(cx: &mut BuildCx) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 40.0));
    cx.on_tap(e, || {});
    cx.bind_semantics(e, || Semantics {
        role: Role::Button,
        label: Some("Box".to_owned()),
        ..Semantics::default()
    });
    e
}

/// An adjustable 200 × 40 dp slider named `name`, with the range `range` reads, that logs what
/// it is asked under `name` and writes a `Set` value into `range`.
fn adjustable(
    cx: &mut BuildCx,
    log: &Log,
    name: &'static str,
    range: Signal<Option<RangeValue>>,
) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(200.0, 40.0));
    let log = log.clone();
    cx.on_adjust(e, move |a| {
        log.borrow_mut().push((name, a));
        if let Adjust::Set(v) = a {
            range.update(|r| {
                if let Some(r) = r {
                    r.value = v;
                }
            });
        }
    });
    e
}

fn slider_semantics(
    cx: &mut BuildCx,
    e: ElementId,
    label: &'static str,
    range: Signal<Option<RangeValue>>,
) {
    cx.bind_semantics(e, move || Semantics {
        role: Role::Slider,
        label: Some(label.to_owned()),
        range: range.get(),
        ..Semantics::default()
    });
}

fn build(cx: &mut BuildCx, log: &Log, claims: &Rc<RefCell<Vec<Key>>>) -> (Handles, ElementId) {
    let range = signal(Some(RangeValue::new(0.5, 0.0, 1.0)));
    let (disabled, enabled, hidden, takes) =
        (signal(false), signal(true), signal(false), signal(true));
    let root = cx.element();
    let before = tappable(cx);
    let slider = adjustable(cx, log, "slider", range);
    cx.bind_semantics(slider, move || Semantics {
        role: Role::Slider,
        label: Some("Level".to_owned()),
        value: Some("50%".to_owned()),
        range: range.get(),
        disabled: disabled.get(),
        hidden: hidden.get(),
        ..Semantics::default()
    });
    cx.bind_enabled(slider, enabled);
    let handle = FocusHandle::new();
    cx.bind_focus_handle(slider, &handle);
    let after = tappable(cx);

    let group = cx.element();
    let member_range = signal(Some(RangeValue::new(5.0, 0.0, 10.0).with_step(1.0)));
    let member = adjustable(cx, log, "member", member_range);
    slider_semantics(cx, member, "Member", member_range);
    let member2 = tappable(cx);
    cx.set_children(group, &[member, member2]);
    cx.set_focus_group(group, true);

    let claimed_range = signal(Some(RangeValue::new(0.5, 0.0, 1.0)));
    let claimed = adjustable(cx, log, "claimed", claimed_range);
    slider_semantics(cx, claimed, "Claimed", claimed_range);
    let c = claims.clone();
    cx.on_key(claimed, move |e| {
        c.borrow_mut().push(e.key);
        takes.get_untracked()
    });

    let scope = create_scope(None);
    let removable_range = signal(Some(RangeValue::new(0.5, 0.0, 1.0)));
    let removable = scope.run(|| {
        let e = adjustable(cx, log, "removable", removable_range);
        slider_semantics(cx, e, "Removable", removable_range);
        e
    });
    // A range alone makes nothing adjustable.
    let meter = cx.element();
    cx.bind_layout(meter, || sized(200.0, 8.0));
    cx.bind_semantics(meter, || Semantics {
        role: Role::ProgressIndicator,
        label: Some("Meter".to_owned()),
        range: Some(RangeValue::new(0.5, 0.0, 1.0)),
        ..Semantics::default()
    });
    cx.set_children(
        root,
        &[before, slider, after, group, claimed, removable, meter],
    );
    let handles = Handles {
        env: cx.env(),
        range,
        disabled,
        enabled,
        hidden,
        takes,
        scope,
        handle,
        ids: [
            before, slider, after, member, member2, claimed, removable, meter,
        ],
    };
    (handles, root)
}

fn built() -> Built {
    let log: Log = Rc::default();
    let claims: Rc<RefCell<Vec<Key>>> = Rc::default();
    let made = slot::<Handles>();
    let (m, l, c) = (made.clone(), log.clone(), claims.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (handles, root) = build(cx, &l, &c);
            m.set(Some(handles));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("first frame");
    let h = take(&made);
    let [
        before,
        slider,
        after,
        member,
        member2,
        claimed,
        removable,
        meter,
    ] = h.ids;
    Built {
        app,
        frames: 1,
        log,
        claims,
        h,
        before,
        slider,
        after,
        member,
        member2,
        claimed,
        removable,
        meter,
    }
}

impl Built {
    fn focus_on(&mut self, e: ElementId) {
        let env = self.h.env;
        self.app.update(|| env.focus.set(Some(e)));
    }

    fn focus(&mut self) -> Option<ElementId> {
        let env = self.h.env;
        self.app.update(|| env.focus.get_untracked())
    }

    fn press(&mut self, key: Key) -> bool {
        self.app.key_event(KeyEvent::new(key, NONE))
    }

    /// What the handlers were asked since the last call.
    fn asked(&mut self) -> Vec<(&'static str, Adjust)> {
        self.log.borrow_mut().drain(..).collect()
    }

    /// `e`'s node id in the last tree.
    fn node(&mut self, e: ElementId) -> NodeId {
        self.app.accessibility_tree();
        self.app.a11y_node(e).expect("the element has a node")
    }

    /// Which of Click, Focus, Increment, Decrement and SetValue `e`'s node offers, in a tree
    /// built now.
    fn offered(&mut self, e: ElementId) -> Vec<Action> {
        let update = self.app.accessibility_tree();
        let id = self.app.a11y_node(e).expect("the element has a node id");
        let node = &update
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .expect("the element's node is in the tree")
            .1;
        [
            Action::Click,
            Action::Focus,
            Action::Increment,
            Action::Decrement,
            Action::SetValue,
        ]
        .into_iter()
        .filter(|&a| node.supports_action(a))
        .collect()
    }

    fn act(&mut self, e: ElementId, action: Action, data: Option<ActionData>) -> bool {
        let target_node = self.node(e);
        self.app.accessibility_action(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node,
            data,
        })
    }

    fn set_value(&mut self, e: ElementId, v: f64) -> bool {
        self.act(e, Action::SetValue, Some(ActionData::NumericValue(v)))
    }

    /// Draws the next frame, if one is wanted; true when it was.
    fn frame(&mut self) -> bool {
        self.frames += 1;
        self.app.frame(self.frames * FRAME_NS).is_some()
    }

    /// Draws what waits, so that a frame wanted after it comes from what follows.
    fn settle(&mut self) {
        self.frame();
        assert!(!self.frame(), "nothing waits after a frame");
    }

    /// Whether a frame is wanted now (drawing it).
    fn wants_a_frame(&mut self) -> bool {
        self.frame()
    }

    fn set_range(&mut self, range: Option<RangeValue>) {
        let r = self.h.range;
        self.app.update(|| r.set(range));
        self.frame();
    }
}

const THREE: [Action; 3] = [Action::Increment, Action::Decrement, Action::SetValue];

#[test]
fn an_adjustable_node_offers_the_three_actions() {
    let mut b = built();
    let slider = b.slider;
    // The focus, and the three; no click, as it has nothing a click runs.
    assert_eq!(
        b.offered(slider),
        [
            Action::Focus,
            Action::Increment,
            Action::Decrement,
            Action::SetValue
        ]
    );
    // A tappable box offers none of the three.
    let before = b.before;
    assert_eq!(b.offered(before), [Action::Click, Action::Focus]);
}

#[test]
fn a_disabled_adjustable_offers_nothing() {
    let mut b = built();
    let slider = b.slider;
    let node = b.node(slider);
    let disabled = b.h.disabled;
    b.app.update(|| disabled.set(true));
    b.frame();
    assert_eq!(b.offered(slider), []);
    // A request built from the earlier tree is refused, and so are the keys.
    for action in THREE {
        let data = (action == Action::SetValue).then_some(ActionData::NumericValue(0.2));
        assert!(!b.app.accessibility_action(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: node,
            data,
        }));
    }
    b.focus_on(slider);
    b.press(Key::Right);
    b.press(Key::End);
    assert_eq!(b.asked(), []);

    // An enabled value that reads false: the tree still offers them (as a click), and each
    // is refused when it comes.
    b.app.update(|| disabled.set(false));
    let enabled = b.h.enabled;
    b.app.update(|| enabled.set(false));
    b.frame();
    assert!(!b.act(slider, Action::Increment, None));
    assert!(!b.set_value(slider, 0.2));
    b.focus_on(slider);
    b.press(Key::Right);
    assert_eq!(b.asked(), []);
    b.app.update(|| enabled.set(true));
    assert!(b.act(slider, Action::Increment, None));
    assert_eq!(b.asked(), [("slider", Adjust::Increment)]);
}

#[test]
fn increment_and_decrement_run_the_handler() {
    let mut b = built();
    let slider = b.slider;
    assert!(b.act(slider, Action::Increment, None));
    assert!(b.act(slider, Action::Decrement, None));
    assert_eq!(
        b.asked(),
        [("slider", Adjust::Increment), ("slider", Adjust::Decrement)]
    );
    // A service's action moves no focus.
    assert_eq!(b.focus(), None);
}

#[test]
fn set_value_is_clamped_into_the_range() {
    let mut b = built();
    let slider = b.slider;
    for (asked, set) in [
        (0.25, 0.25),
        (5.0, 1.0),
        (-3.0, 0.0),
        // Clamped before it becomes an `f32`: past `f32::MAX` it is the end, not infinity.
        (1e300, 1.0),
        (-1e300, 0.0),
    ] {
        assert!(b.set_value(slider, asked), "{asked}");
        assert_eq!(b.asked(), [("slider", Adjust::Set(set))], "{asked}");
    }
}

#[test]
fn a_non_finite_set_value_is_refused() {
    let mut b = built();
    let slider = b.slider;
    b.settle();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(!b.set_value(slider, bad), "{bad}");
    }
    assert_eq!(b.asked(), []);
    assert!(!b.wants_a_frame(), "a refusal asks for no frame");
}

#[test]
fn set_value_without_a_range_is_refused() {
    let mut b = built();
    let slider = b.slider;
    // No range, a range whose min is not below its max, and one with a NaN end: none of
    // them is a range, for the tree, a service and the keys alike.
    for range in [
        None,
        Some(RangeValue::new(0.5, 1.0, 0.0)),
        Some(RangeValue::new(0.5, 1.0, 1.0)),
        Some(RangeValue::new(0.5, f32::NAN, 1.0)),
        Some(RangeValue::new(f32::NAN, 0.0, 1.0)),
    ] {
        b.set_range(range);
        b.settle();
        assert_eq!(b.offered(slider), [Action::Focus], "{range:?}");
        assert!(!b.act(slider, Action::Increment, None), "{range:?}");
        assert!(!b.act(slider, Action::Decrement, None), "{range:?}");
        assert!(!b.set_value(slider, 0.5), "{range:?}");
        assert!(!b.wants_a_frame(), "{range:?}: no frame");
        b.focus_on(slider);
        for key in [Key::Right, Key::Home, Key::End, Key::PageUp] {
            b.focus_on(slider);
            b.press(key);
        }
        assert_eq!(b.asked(), [], "{range:?}");
    }
}

#[test]
fn set_value_with_the_wrong_data_is_refused() {
    let mut b = built();
    let slider = b.slider;
    for (action, data) in [
        (Action::SetValue, None),
        (Action::SetValue, Some(ActionData::Value("0.5".into()))),
        (Action::Increment, Some(ActionData::NumericValue(1.0))),
        (
            Action::Decrement,
            Some(ActionData::ScrollUnit(ScrollUnit::Page)),
        ),
    ] {
        b.settle();
        assert!(!b.act(slider, action, data.clone()), "{action:?} {data:?}");
        assert!(!b.wants_a_frame(), "{action:?} {data:?}: no frame");
    }
    assert_eq!(b.asked(), []);
}

#[test]
fn an_action_on_a_removed_element_is_refused() {
    let mut b = built();
    let removable = b.removable;
    let node = b.node(removable);
    let scope = b.h.scope;
    b.app.update(|| scope.dispose());
    b.settle();
    let request = |action, data| ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data,
    };
    assert!(!b.app.accessibility_action(request(Action::Increment, None)));
    assert!(!b.app.accessibility_action(request(
        Action::SetValue,
        Some(ActionData::NumericValue(0.2))
    )));
    assert!(!b.wants_a_frame(), "no frame for a refusal");
    // No longer shown: hidden since the tree was built.
    let slider = b.slider;
    let node = b.node(slider);
    let hidden = b.h.hidden;
    b.app.update(|| hidden.set(true));
    b.settle();
    assert!(!b.app.accessibility_action(ActionRequest {
        action: Action::Decrement,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }));
    assert!(!b.wants_a_frame(), "no frame for a refusal");
    assert_eq!(b.asked(), []);
}

#[test]
fn arrows_adjust_a_focused_adjustable() {
    let mut b = built();
    let slider = b.slider;
    b.focus_on(slider);
    for key in [Key::Right, Key::Up, Key::Left, Key::Down] {
        assert!(b.press(key), "{key:?}");
    }
    assert_eq!(
        b.asked(),
        [
            ("slider", Adjust::Increment),
            ("slider", Adjust::Increment),
            ("slider", Adjust::Decrement),
            ("slider", Adjust::Decrement),
        ]
    );
    assert_eq!(b.focus(), Some(slider), "no arrow moved the focus");
    // A held arrow's repeats adjust it too.
    assert!(
        b.app
            .key_event(KeyEvent::new(Key::Right, NONE).with_repeat(true))
    );
    assert_eq!(b.asked(), [("slider", Adjust::Increment)]);
    // With a modifier an arrow is not an adjustable key.
    b.app.key_event(KeyEvent::new(Key::Right, SHIFT));
    assert_eq!(b.asked(), []);

    // Inside a focus group the focused adjustable element takes the arrows.
    let member = b.member;
    b.focus_on(member);
    assert!(b.press(Key::Right));
    assert!(b.press(Key::Down));
    assert_eq!(
        b.asked(),
        [("member", Adjust::Increment), ("member", Adjust::Decrement)]
    );
    assert_eq!(b.focus(), Some(member));
    // Off the adjustable element, the group's arrows move the focus as before.
    let member2 = b.member2;
    b.focus_on(member2);
    assert!(b.press(Key::Left));
    assert_eq!(b.focus(), Some(member));
    assert_eq!(b.asked(), []);
}

#[test]
fn home_and_end_set_the_ends() {
    let mut b = built();
    let slider = b.slider;
    b.focus_on(slider);
    assert!(b.press(Key::Home));
    assert!(b.press(Key::End));
    assert_eq!(
        b.asked(),
        [("slider", Adjust::Set(0.0)), ("slider", Adjust::Set(1.0))]
    );
}

#[test]
fn page_keys_move_a_tenth_of_the_range() {
    let mut b = built();
    let slider = b.slider;
    b.set_range(Some(RangeValue::new(50.0, 0.0, 100.0)));
    b.focus_on(slider);
    // Each step reads the value the last one wrote.
    assert!(b.press(Key::PageUp));
    assert!(b.press(Key::PageUp));
    assert!(b.press(Key::PageDown));
    assert_eq!(
        b.asked(),
        [
            ("slider", Adjust::Set(60.0)),
            ("slider", Adjust::Set(70.0)),
            ("slider", Adjust::Set(60.0)),
        ]
    );
    // Clamped at the ends.
    b.set_range(Some(RangeValue::new(95.0, 0.0, 100.0)));
    b.focus_on(slider);
    assert!(b.press(Key::PageUp));
    b.set_range(Some(RangeValue::new(5.0, 0.0, 100.0)));
    b.focus_on(slider);
    assert!(b.press(Key::PageDown));
    assert_eq!(
        b.asked(),
        [("slider", Adjust::Set(100.0)), ("slider", Adjust::Set(0.0))]
    );
}

#[test]
fn a_claim_runs_before_the_adjustable_keys() {
    let mut b = built();
    let claimed = b.claimed;
    b.focus_on(claimed);
    assert!(b.press(Key::Right));
    assert_eq!(*b.claims.borrow(), [Key::Right]);
    assert_eq!(b.asked(), [], "the claim took it");
    // Refused by the claim, the key adjusts.
    let takes = b.h.takes;
    b.app.update(|| takes.set(false));
    assert!(b.press(Key::Right));
    assert_eq!(*b.claims.borrow(), [Key::Right, Key::Right]);
    assert_eq!(b.asked(), [("claimed", Adjust::Increment)]);
}

#[test]
fn an_adjustable_element_is_a_tab_stop() {
    let mut b = built();
    let (before, slider, after) = (b.before, b.slider, b.after);
    b.focus_on(before);
    assert!(b.press(Key::Tab));
    assert_eq!(b.focus(), Some(slider));
    assert!(b.press(Key::Tab));
    assert_eq!(b.focus(), Some(after));
    // With no range it is still a stop, and a service may focus it.
    b.set_range(None);
    b.focus_on(before);
    assert!(b.press(Key::Tab));
    assert_eq!(b.focus(), Some(slider));
    b.focus_on(after);
    assert!(b.act(slider, Action::Focus, None));
    assert_eq!(b.focus(), Some(slider));
    // A focus handle may move the focus to it too.
    b.focus_on(after);
    let handle = b.h.handle;
    b.app.update(|| handle.focus());
    assert_eq!(b.focus(), Some(slider));
    // Enter on it clicks nothing, as it has no click.
    assert!(!b.press(Key::Enter));
    // Disabled, it is no stop.
    let disabled = b.h.disabled;
    b.app.update(|| disabled.set(true));
    b.frame();
    b.focus_on(before);
    assert!(b.press(Key::Tab));
    assert_eq!(b.focus(), Some(after));
}

#[test]
fn a_range_without_a_handler_offers_nothing() {
    let mut b = built();
    let meter = b.meter;
    assert_eq!(b.offered(meter), []);
    b.settle();
    assert!(!b.act(meter, Action::Increment, None));
    assert!(!b.act(meter, Action::Decrement, None));
    assert!(!b.set_value(meter, 0.5));
    assert!(!b.wants_a_frame(), "no frame for a refusal");
    assert_eq!(b.asked(), []);
}

#[test]
fn an_adjustable_field_keeps_its_own_keys() {
    let log: Log = Rc::default();
    let made = slot::<(Env, ElementId)>();
    let (m, l) = (made.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let range = signal(Some(RangeValue::new(0.5, 0.0, 1.0)));
            let input = field(cx, InputKind::Text);
            let l = l.clone();
            cx.on_adjust(input, move |a| l.borrow_mut().push(("field", a)));
            slider_semantics(cx, input, "Field", range);
            cx.set_children(root, &[input]);
            m.set(Some((cx.env(), input)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("first frame");
    let (env, input) = take(&made);
    app.update(|| env.focus.set(Some(input)));
    // The field's caret moves take them; no adjust is asked.
    for key in [Key::Left, Key::Right, Key::Home, Key::End] {
        assert!(app.key_event(KeyEvent::new(key, NONE)), "{key:?}");
    }
    assert!(log.borrow().is_empty());
}
