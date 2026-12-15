//! The enabled value on an element's activation handlers ([`BuildCx::bind_enabled`]), driven
//! through an [`App`] by touch, by keys and by accessibility actions.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, ActionData, ActionRequest, ScrollUnit, TreeId};
use framebind_layout::{Dimension, LayoutStyle, Offsets, Position};
use framebind_render::color::Rgba;
use framebind_text::{Font, TextPainter};

use crate::{
    App, Axis, BuildCx, ElementId, EnabledValue, Key, KeyEvent, Modifiers, PointerEvent,
    PointerPhase, Scope, Signal, Visual, create_scope, effect, memo, signal,
};

const FONT: &[u8] = include_bytes!("../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const MS: i64 = 1_000_000;

type Log = Rc<RefCell<Vec<String>>>;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

fn placed(x: f32, y: f32, w: f32, h: f32) -> LayoutStyle {
    LayoutStyle {
        position: Position::Absolute,
        inset: Offsets {
            start: Some(x),
            top: Some(y),
            ..Offsets::default()
        },
        width: Dimension::Dp(w),
        height: Dimension::Dp(h),
        ..LayoutStyle::default()
    }
}

fn filled() -> Visual {
    Visual {
        background: Some(Rgba(200, 200, 200, 255)),
        ..Visual::default()
    }
}

/// A function that adds a line to `log`.
fn writer(log: &Log) -> impl Fn(String) + Clone + 'static {
    let log = log.clone();
    move |line| log.borrow_mut().push(line)
}

/// What the button's handlers follow.
#[derive(Clone, Copy, PartialEq)]
enum Gate {
    /// No [`BuildCx::bind_enabled`] call.
    None,
    /// The gate signal itself.
    Signal,
    /// A memo: the gate signal and the second input both true.
    Memo,
}

#[derive(Clone, Copy)]
struct Setup {
    gate: Gate,
    /// The gate signal's first value.
    open: bool,
    /// The button has an `on_activate` too.
    activate: bool,
}

const CLOSED: Setup = Setup {
    gate: Gate::Signal,
    open: false,
    activate: false,
};

/// What the root closure hands out.
#[derive(Clone, Copy)]
struct Built {
    button: ElementId,
    gate: Signal<bool>,
    second: Signal<bool>,
    focus: Signal<Option<ElementId>>,
}

/// A 400 × 400 dp parent with its own `on_tap`, and inside it a 100 × 50 dp button at the
/// origin with every activation handler, each logging what it got. At 1 px per dp.
struct Fixture {
    app: App,
    log: Log,
    builds: Rc<Cell<usize>>,
    built: Built,
    /// Test time in ms: each event moves it on 10 ms.
    now: i64,
}

/// Gives `e` every handler the gate covers, each logging to `log`.
fn add_activation_handlers(cx: &mut BuildCx, e: ElementId, log: &Log, activate: bool) {
    let say = writer(log);
    let s = say.clone();
    cx.on_press_change(e, move |down| s(format!("press {down}")));
    let s = say.clone();
    cx.on_tap(e, move || s("tap".to_owned()));
    let s = say.clone();
    cx.on_tap_at(e, move |x, y| s(format!("tap at {x} {y}")));
    let s = say.clone();
    cx.on_double_tap_at(e, move |x, y| s(format!("double at {x} {y}")));
    let s = say.clone();
    cx.on_long_press(e, move || s("long press".to_owned()));
    let s = say.clone();
    cx.on_long_press_at(e, move |x, y| s(format!("long press at {x} {y}")));
    let s = say.clone();
    cx.on_long_press_drag(e, move |p| s(format!("drag {:?}", p.phase)));
    if activate {
        cx.on_activate(e, move || say("activate".to_owned()));
    }
}

fn fixture(setup: Setup) -> Fixture {
    let log: Log = Rc::default();
    let builds = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (l, b, o) = (log.clone(), builds.clone(), out.clone());
    let mut app = App::new(painter(), move || {
        let (gate, second) = (signal(setup.open), signal(true));
        move |cx: &mut BuildCx| {
            b.set(b.get() + 1);
            let root = cx.element();
            let parent = cx.element();
            cx.bind_layout(parent, || placed(0.0, 0.0, 400.0, 400.0));
            cx.bind_visual(parent, filled);
            let say = writer(&l);
            cx.on_tap(parent, move || say("parent tap".to_owned()));
            let button = cx.element();
            cx.bind_layout(button, || placed(0.0, 0.0, 100.0, 50.0));
            cx.bind_visual(button, filled);
            add_activation_handlers(cx, button, &l, setup.activate);
            match setup.gate {
                Gate::None => {}
                Gate::Signal => cx.bind_enabled(button, gate),
                Gate::Memo => cx.bind_enabled(button, memo(move || gate.get() && second.get())),
            }
            cx.set_children(parent, &[button]);
            cx.set_children(root, &[parent]);
            let focus = cx.env().focus;
            o.set(Some(Built {
                button,
                gate,
                second,
                focus,
            }));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    let built = out.get().expect("built");
    Fixture {
        app,
        log,
        builds,
        built,
        now: 0,
    }
}

impl Fixture {
    fn event(&mut self, phase: PointerPhase, x: f32, y: f32) {
        self.now += 10;
        self.app
            .pointer(PointerEvent::touch(phase, 0, x, y, self.now * MS));
    }

    fn down(&mut self) {
        self.event(PointerPhase::Down, 50.0, 25.0);
    }

    fn up(&mut self) {
        self.event(PointerPhase::Up, 50.0, 25.0);
    }

    /// Moves time on far enough that the next tap starts no double tap.
    fn pause(&mut self) {
        self.now += 1_000;
    }

    fn tap_at(&mut self, x: f32, y: f32) {
        self.event(PointerPhase::Down, x, y);
        self.event(PointerPhase::Up, x, y);
        self.pause();
    }

    /// A tap on the button, at (50, 25) dp.
    fn tap(&mut self) {
        self.tap_at(50.0, 25.0);
    }

    fn double_tap(&mut self) {
        for _ in 0..2 {
            self.down();
            self.up();
        }
        self.pause();
    }

    /// Frames every 16 ms for 640 ms: a held finger's long press fires among them.
    fn hold(&mut self) {
        for _ in 0..40 {
            self.now += 16;
            self.app.frame(self.now * MS);
        }
    }

    /// A long press on the button, then a drag 60 dp down and the release.
    fn long_press_and_drag(&mut self) {
        self.down();
        self.hold();
        self.event(PointerPhase::Move, 50.0, 85.0);
        self.event(PointerPhase::Up, 50.0, 85.0);
        self.pause();
    }

    /// Draws frames until none is wanted.
    fn settle(&mut self) {
        for _ in 0..600 {
            self.now += 16;
            if !self.app.frame(self.now * MS).is_some_and(|f| f.wants_next) {
                return;
            }
        }
        panic!("the app never went idle");
    }

    fn set_gate(&mut self, open: bool) {
        let gate = self.built.gate;
        self.app.update(|| gate.set(open));
    }

    fn set_second(&mut self, open: bool) {
        let second = self.built.second;
        self.app.update(|| second.set(open));
    }

    fn focus_button(&mut self) {
        let Built { button, focus, .. } = self.built;
        self.app.update(|| focus.set(Some(button)));
    }

    fn focused(&mut self) -> Option<ElementId> {
        let focus = self.built.focus;
        self.app.update(|| focus.get_untracked())
    }

    fn key(&mut self, key: Key) -> bool {
        self.app.key_event(KeyEvent::new(key, Modifiers::default()))
    }

    fn held_key(&mut self, key: Key) -> bool {
        self.app
            .key_event(KeyEvent::new(key, Modifiers::default()).with_repeat(true))
    }

    /// An accessibility click on the button's node in a freshly built tree.
    fn click(&mut self) -> bool {
        click(&mut self.app, self.built.button)
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.log.borrow_mut())
    }
}

/// An accessibility click on `e`'s node in a freshly built tree.
fn click(app: &mut App, e: ElementId) -> bool {
    act(app, e, Action::Click, None)
}

fn act(app: &mut App, e: ElementId, action: Action, data: Option<ActionData>) -> bool {
    app.accessibility_tree();
    let node = app.a11y_node(e).expect("the element has a node");
    app.accessibility_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data,
    })
}

const TAPPED: [&str; 4] = ["press true", "press false", "tap", "tap at 50 25"];

#[test]
fn a_closed_gate_runs_no_tap() {
    let mut f = fixture(CLOSED);
    f.tap();
    assert_eq!(
        f.take(),
        ["press false"],
        "neither on_tap nor on_tap_at, and no parent's tap: the touch stays the button's"
    );
    // The parent itself still taps.
    f.tap_at(200.0, 200.0);
    assert_eq!(f.take(), ["parent tap"]);
    // The same tap, open.
    f.set_gate(true);
    f.tap();
    assert_eq!(f.take(), TAPPED);
}

#[test]
fn a_closed_gate_runs_no_double_tap_or_long_press() {
    let mut f = fixture(CLOSED);
    f.double_tap();
    assert_eq!(
        f.take(),
        ["press false", "press false"],
        "no tap, no double tap"
    );
    f.long_press_and_drag();
    assert_eq!(
        f.take(),
        ["press false", "drag End"],
        "no long press, no long press at, no drag Update; the drag's end always comes"
    );
    // The same gestures, open.
    f.set_gate(true);
    f.double_tap();
    assert_eq!(
        f.take(),
        [
            "press true",
            "press false",
            "tap",
            "tap at 50 25",
            "press true",
            "press false",
            "double at 50 25"
        ]
    );
    f.long_press_and_drag();
    assert_eq!(
        f.take(),
        [
            "press true",
            "press false",
            "long press",
            "long press at 50 25",
            "drag Update",
            "drag End"
        ]
    );
}

#[test]
fn a_closed_gate_shows_no_press_but_releases_one() {
    let mut f = fixture(CLOSED);
    f.down();
    assert!(f.take().is_empty(), "no pressed look while closed");
    f.up();
    assert_eq!(f.take(), ["press false"], "the release always comes");
    f.pause();
    // A press begun open and closed mid-press gets its release.
    f.set_gate(true);
    f.down();
    assert_eq!(f.take(), ["press true"]);
    f.set_gate(false);
    f.up();
    assert_eq!(f.take(), ["press false"]);
}

#[test]
fn a_closed_gate_refuses_enter_and_space() {
    for activate in [false, true] {
        let mut f = fixture(Setup { activate, ..CLOSED });
        f.focus_button();
        assert!(!f.key(Key::Enter), "Enter is the system's");
        assert!(!f.key(Key::Char(' ')), "Space is the system's");
        assert!(!f.held_key(Key::Enter), "a held Enter too");
        assert!(f.take().is_empty(), "no handler ran");
        assert_eq!(f.focused(), Some(f.built.button), "the focus stays");
        // The same keys, open.
        f.set_gate(true);
        let ran: &[&str] = if activate {
            &["activate"]
        } else {
            &["tap", "tap at 50 25"]
        };
        assert!(f.key(Key::Enter));
        assert_eq!(f.take(), ran);
        assert!(f.key(Key::Char(' ')));
        assert_eq!(f.take(), ran);
        assert!(f.held_key(Key::Enter), "a held key is taken with no click");
        assert!(f.take().is_empty());
    }
}

#[test]
fn a_closed_gate_refuses_the_accessibility_click() {
    for activate in [false, true] {
        let mut f = fixture(Setup { activate, ..CLOSED });
        assert!(!f.click(), "refused");
        assert!(f.take().is_empty(), "neither on_activate nor on_tap ran");
        // The same click, open.
        f.set_gate(true);
        assert!(f.click());
        let ran: &[&str] = if activate {
            &["activate"]
        } else {
            &["tap", "tap at 50 25"]
        };
        assert_eq!(f.take(), ran);
    }
}

#[test]
fn the_gate_opens_again_without_a_rebuild() {
    let mut f = fixture(CLOSED);
    f.tap();
    assert_eq!(f.take(), ["press false"]);
    f.settle();
    f.set_gate(true);
    assert!(
        f.app.frame((f.now + 16) * MS).is_none(),
        "writing the value asks for no frame"
    );
    f.tap();
    assert_eq!(f.take(), TAPPED);
    f.focus_button();
    assert!(f.key(Key::Enter));
    assert_eq!(f.take(), ["tap", "tap at 50 25"]);
    assert!(f.click());
    assert_eq!(f.take(), ["tap", "tap at 50 25"]);
    // Closed again, and open again.
    f.set_gate(false);
    f.tap();
    assert!(!f.key(Key::Enter));
    assert!(!f.click());
    assert_eq!(f.take(), ["press false"]);
    f.set_gate(true);
    f.tap();
    assert_eq!(f.take(), TAPPED);
    assert_eq!(f.builds.get(), 1, "never rebuilt");
}

#[test]
fn a_memo_gate_follows_its_inputs() {
    let mut f = fixture(Setup {
        gate: Gate::Memo,
        open: true,
        activate: false,
    });
    f.tap();
    assert_eq!(f.take(), TAPPED, "both inputs true: open");
    for (first, second) in [(true, false), (false, true), (false, false)] {
        f.set_gate(first);
        f.set_second(second);
        f.tap();
        assert!(!f.click());
        assert_eq!(f.take(), ["press false"], "{first} and {second}: closed");
    }
    f.set_gate(true);
    f.set_second(true);
    f.tap();
    assert!(f.click());
    assert_eq!(
        f.take(),
        [
            "press true",
            "press false",
            "tap",
            "tap at 50 25",
            "tap",
            "tap at 50 25"
        ],
        "both true again: open"
    );
    assert_eq!(f.builds.get(), 1, "never rebuilt");
}

#[test]
fn a_press_in_progress_does_not_activate_when_the_gate_closes() {
    let mut f = fixture(Setup {
        open: true,
        ..CLOSED
    });
    // A tap whose gate closes between its Down and its Up.
    f.down();
    f.set_gate(false);
    f.up();
    f.pause();
    assert_eq!(f.take(), ["press true", "press false"], "no tap");
    // A long press whose gate closes before its timer.
    f.set_gate(true);
    f.down();
    f.set_gate(false);
    f.hold();
    f.up();
    f.pause();
    assert_eq!(
        f.take(),
        ["press true", "press false", "drag End"],
        "no long press; the drag's lone End"
    );
    // A drag that follows a long press gets no Update once the gate closes, but its End.
    f.set_gate(true);
    f.down();
    f.hold();
    f.event(PointerPhase::Move, 50.0, 85.0);
    f.set_gate(false);
    f.event(PointerPhase::Move, 50.0, 125.0);
    f.event(PointerPhase::Up, 50.0, 125.0);
    f.pause();
    assert_eq!(
        f.take(),
        [
            "press true",
            "press false",
            "long press",
            "long press at 50 25",
            "drag Update",
            "drag End"
        ]
    );
    // Closed at the Down and open at the release: the tap runs, with no pressed look.
    f.down();
    f.set_gate(true);
    f.up();
    assert_eq!(f.take(), ["press false", "tap", "tap at 50 25"]);
}

#[test]
fn a_drag_under_way_gets_one_end_when_the_gate_closes() {
    for (ending, end) in [
        (PointerPhase::Up, "drag End"),
        (PointerPhase::Cancel, "drag Cancel"),
    ] {
        let mut f = fixture(Setup {
            open: true,
            ..CLOSED
        });
        f.down();
        f.hold();
        f.event(PointerPhase::Move, 50.0, 85.0);
        assert_eq!(
            f.take(),
            [
                "press true",
                "press false",
                "long press",
                "long press at 50 25",
                "drag Update"
            ]
        );
        f.set_gate(false);
        f.event(PointerPhase::Move, 50.0, 125.0);
        f.event(PointerPhase::Move, 50.0, 165.0);
        f.event(ending, 50.0, 165.0);
        f.pause();
        assert_eq!(
            f.take(),
            [end],
            "no Update once closed, and exactly one end"
        );
        f.hold();
        assert!(f.take().is_empty(), "nothing after the gesture");
    }
}

#[test]
fn a_drag_whose_long_press_was_refused_gets_a_lone_end() {
    // Open, a long press released without a move ends its drag with no Update before it: a
    // lone End is what a drag handler already gets.
    let mut f = fixture(Setup {
        open: true,
        ..CLOSED
    });
    f.down();
    f.hold();
    f.up();
    f.pause();
    assert_eq!(
        f.take(),
        [
            "press true",
            "press false",
            "long press",
            "long press at 50 25",
            "drag End"
        ]
    );
    // Closed at the long press: the gate keeps no record of what it refused, so the drag's
    // End still comes, alone.
    f.set_gate(false);
    f.long_press_and_drag();
    assert_eq!(f.take(), ["press false", "drag End"]);
}

#[test]
fn a_panicking_gate_on_the_key_path_flushes_then_re_raises() {
    let log: Log = Rc::default();
    let seen = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (l, s, o) = (log.clone(), seen.clone(), out.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let button = cx.element();
            cx.bind_layout(button, || placed(0.0, 0.0, 100.0, 50.0));
            cx.bind_visual(button, filled);
            let say = writer(&l);
            cx.on_tap(button, move || say("tap".to_owned()));
            let (fail, wrote) = (signal(false), signal(0));
            let s = s.clone();
            effect(move || s.set(wrote.get()));
            let gate = memo(move || {
                if fail.get() {
                    wrote.set(wrote.get_untracked() + 1);
                    panic!("the gate failed");
                }
                true
            });
            cx.bind_enabled(button, gate);
            cx.set_children(root, &[button]);
            o.set(Some((button, fail, cx.env().focus)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some());
    let (button, fail, focus) = out.get().expect("built");
    app.update(|| focus.set(Some(button)));
    app.update(|| fail.set(true));
    let enter = |app: &mut App| app.key_event(KeyEvent::new(Key::Enter, Modifiers::default()));
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| enter(&mut app)));
    assert!(failed.is_err(), "the panic reaches the caller");
    assert_eq!(
        seen.get(),
        1,
        "after a flush: the effect saw the memo's write"
    );
    assert!(log.borrow().is_empty(), "nothing ran");
    app.update(|| fail.set(false));
    assert!(enter(&mut app), "the gate reads again");
    assert_eq!(std::mem::take(&mut *log.borrow_mut()), ["tap"]);
}

#[test]
fn the_test_activation_goes_through_the_gate() {
    let mut f = fixture(Setup {
        activate: true,
        ..CLOSED
    });
    assert!(!f.app.activate(f.built.button), "refused while closed");
    assert!(f.take().is_empty());
    f.set_gate(true);
    assert!(f.app.activate(f.built.button));
    assert_eq!(f.take(), ["activate"]);
}

#[test]
fn pans_and_scroll_pages_ignore_the_gate() {
    let log: Log = Rc::default();
    let out = Rc::new(Cell::new(None));
    let (l, o) = (log.clone(), out.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let pane = cx.element();
            cx.bind_layout(pane, || placed(0.0, 0.0, 400.0, 400.0));
            cx.bind_visual(pane, filled);
            let say = writer(&l);
            let s = say.clone();
            cx.on_down(pane, move || {
                s("down".to_owned());
                false
            });
            let s = say.clone();
            cx.on_pan(pane, Axis::Vertical, move |p| {
                s(format!("pan {:?}", p.phase))
            });
            cx.on_scroll_page(pane, move |step| {
                say(format!("page {step:?}"));
                true
            });
            cx.bind_enabled(pane, signal(false));
            cx.set_children(root, &[pane]);
            o.set(Some(pane));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some());
    let pane = out.get().expect("built");
    let touch = |phase, y: f32, ms: i64| PointerEvent::touch(phase, 0, 200.0, y, ms * MS);
    app.pointer(touch(PointerPhase::Down, 100.0, 0));
    app.pointer(touch(PointerPhase::Move, 140.0, 10));
    app.pointer(touch(PointerPhase::Move, 180.0, 20));
    app.pointer(touch(PointerPhase::Up, 180.0, 30));
    assert_eq!(
        std::mem::take(&mut *log.borrow_mut()),
        ["down", "pan Start", "pan Update", "pan End"]
    );
    let page = Some(ActionData::ScrollUnit(ScrollUnit::Page));
    assert!(act(&mut app, pane, Action::ScrollDown, page));
    assert_eq!(std::mem::take(&mut *log.borrow_mut()), ["page Forward"]);
}

#[test]
fn the_gate_changes_neither_the_tree_nor_the_focus_order() {
    let mut f = fixture(CLOSED);
    let update = f.app.accessibility_tree();
    let node = f.app.a11y_node(f.built.button).expect("a node");
    let (_, n) = update
        .nodes
        .iter()
        .find(|(id, _)| *id == node)
        .expect("in the tree");
    assert!(!n.is_disabled(), "the gate is not Semantics::disabled");
    assert!(n.supports_action(Action::Click), "a click is still offered");
    assert!(n.supports_action(Action::Focus));
    // Tab reaches the button (after its parent, which taps too).
    let mut reached = Vec::new();
    for _ in 0..2 {
        assert!(f.key(Key::Tab));
        reached.extend(f.focused());
    }
    assert!(reached.contains(&f.built.button), "Tab reaches the button");
    assert!(f.take().is_empty(), "moving the focus runs nothing");
}

#[test]
fn an_element_without_a_gate_is_unchanged() {
    let mut f = fixture(Setup {
        gate: Gate::None,
        ..CLOSED
    });
    f.tap();
    assert_eq!(f.take(), TAPPED);
    f.double_tap();
    assert_eq!(f.take().last().map(String::as_str), Some("double at 50 25"));
    f.long_press_and_drag();
    assert_eq!(
        f.take(),
        [
            "press true",
            "press false",
            "long press",
            "long press at 50 25",
            "drag Update",
            "drag End"
        ]
    );
    f.focus_button();
    assert!(f.key(Key::Enter));
    assert_eq!(f.take(), ["tap", "tap at 50 25"]);
    assert!(f.click());
    assert_eq!(f.take(), ["tap", "tap at 50 25"]);
}

/// A button whose gate is made in a scope of its own, closed; returns the app, the button,
/// the scope, the value and the focus signal.
fn gate_in_a_scope(
    log: &Log,
    use_memo: bool,
) -> (
    App,
    ElementId,
    Scope,
    EnabledValue,
    Signal<Option<ElementId>>,
) {
    let out = Rc::new(Cell::new(None));
    let (l, o) = (log.clone(), out.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let button = cx.element();
            cx.bind_layout(button, || placed(0.0, 0.0, 100.0, 50.0));
            cx.bind_visual(button, filled);
            let say = writer(&l);
            cx.on_tap(button, move || say("tap".to_owned()));
            let scope = create_scope(None);
            let value: EnabledValue = scope.run(|| {
                let closed = signal(false);
                if use_memo {
                    memo(move || closed.get()).into()
                } else {
                    closed.into()
                }
            });
            cx.bind_enabled(button, value);
            cx.set_children(root, &[button]);
            o.set(Some((button, scope, value, cx.env().focus)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    assert!(app.frame(0).is_some());
    let (button, scope, value, focus) = out.get().expect("built");
    (app, button, scope, value, focus)
}

#[test]
fn a_gate_whose_handle_is_gone_is_open() {
    for use_memo in [false, true] {
        let log: Log = Rc::default();
        let (mut app, button, scope, value, focus) = gate_in_a_scope(&log, use_memo);
        let tap = |app: &mut App, ms: i64| {
            app.pointer(PointerEvent::touch(
                PointerPhase::Down,
                0,
                50.0,
                25.0,
                ms * MS,
            ));
            app.pointer(PointerEvent::touch(
                PointerPhase::Up,
                0,
                50.0,
                25.0,
                (ms + 10) * MS,
            ));
        };
        tap(&mut app, 0);
        assert!(log.borrow().is_empty(), "closed while its scope lives");
        assert!(!app.update(|| value.get()));

        app.update(|| scope.dispose());
        // A new closed signal may take the freed slot: the gone handle must not read it.
        let fresh = app.update(|| create_scope(None).run(|| signal(false)));
        assert!(app.update(|| value.get()), "get reads a gone value as true");
        tap(&mut app, 1_000);
        app.update(|| focus.set(Some(button)));
        assert!(app.key_event(KeyEvent::new(Key::Enter, Modifiers::default())));
        assert!(click(&mut app, button));
        assert_eq!(
            std::mem::take(&mut *log.borrow_mut()),
            ["tap", "tap", "tap"],
            "use_memo {use_memo}: touch, key and click all run"
        );
        assert!(!app.update(|| fresh.get_untracked()));
    }
}
