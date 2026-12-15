use crate::testing;
use std::cell::Cell;
use std::rc::Rc;

use accesskit::Action;
use framebind_layout::{Dimension, Direction, LayoutStyle};
use framebind_render::color::{Rgba, to_linear_premul};
use framebind_render::instances::QuadInstance;

use super::{SECOND_NS, painter, sized, style, tree_of};
use crate::test_support::Bomb;
use crate::{
    App, BuildCx, ElementId, Key, KeyEvent, Modifiers, PointerEvent, PointerPhase, Semantics,
    Signal, Transform, Visual, signal,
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
const RED: Rgba = Rgba(200, 0, 0, 255);

fn column(cx: &mut BuildCx, children: &[ElementId]) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || LayoutStyle {
        direction: Direction::Column,
        ..LayoutStyle::default()
    });
    cx.set_children(e, children);
    e
}

/// A 40 × 20 dp box whose taps count into `taps`.
fn tappable(cx: &mut BuildCx, taps: &Rc<Cell<u32>>) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(40.0, 20.0));
    let t = taps.clone();
    cx.on_tap(e, move || t.set(t.get() + 1));
    e
}

fn focused(app: &mut App, focus: Signal<Option<ElementId>>) -> Option<ElementId> {
    app.update(move || focus.get_untracked())
}

/// The quads that look like a focus ring: no fill, a border 2 dp wide at `scale`.
fn rings(app: &mut App, now: i64, scale: f32) -> Vec<QuadInstance> {
    let Some(frame) = app.frame(now) else {
        return Vec::new();
    };
    testing::instances(&frame.scene)
        .quads
        .into_iter()
        .filter(|q| q.fill[3] == 0.0 && (q.border_width - 2.0 * scale).abs() < 1e-3)
        .collect()
}

fn tap_at(app: &mut App, x: f32, y: f32) {
    app.pointer(PointerEvent::touch(PointerPhase::Down, 0, x, y, 0));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, x, y, 0));
}

#[test]
fn focus_order_is_the_trees_focusable_nodes() {
    let taps = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (o, t) = (out.clone(), taps.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let a = tappable(cx, &t);
            // Hidden with its parent, disabled, faded out, culled, press-only: none
            // of them is reached.
            let hidden = tappable(cx, &t);
            let shroud = column(cx, &[hidden]);
            cx.bind_semantics(shroud, || Semantics {
                hidden: true,
                ..Semantics::default()
            });
            let disabled = tappable(cx, &t);
            cx.bind_semantics(disabled, || Semantics {
                disabled: true,
                ..Semantics::default()
            });
            let faded = tappable(cx, &t);
            cx.bind_visual(faded, || Visual::default().opacity(0.0));
            let culled = tappable(cx, &t);
            let clip = column(cx, &[culled]);
            cx.bind_layout(clip, || sized(40.0, 20.0));
            cx.bind_visual(clip, || Visual::default().clip(true));
            cx.bind_transform(clip, || Transform::translate(0.0, 30.0));
            let press = cx.element();
            cx.bind_layout(press, || sized(40.0, 20.0));
            cx.on_press_change(press, |_| {});
            // Nested: depth first, an `on_activate` alone is enough.
            let f = cx.element();
            cx.bind_layout(f, || sized(40.0, 20.0));
            cx.on_activate(f, || {});
            let h = tappable(cx, &t);
            let group = column(cx, &[f, h]);
            let z = tappable(cx, &t);
            let root = column(cx, &[a, shroud, disabled, faded, clip, press, group, z]);
            o.set(Some(([a, f, h, z], cx.env().focus)));
            root
        }
    });
    let ([a, f, h, z], focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());

    // The keyboard's order is the tree's: the nodes that offer Focus, in tree order.
    let update = tree_of(&mut app);
    let offered: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, n)| n.supports_action(Action::Focus))
        .map(|(id, _)| *id)
        .collect();
    let order = [a, f, h, z];
    let ids: Vec<_> = order
        .iter()
        .map(|&e| app.a11y_node(e).expect("a node"))
        .collect();
    assert_eq!(offered, ids);

    for &e in order.iter().chain(&[a]) {
        assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
        assert_eq!(
            focused(&mut app, focus),
            Some(e),
            "Tab wraps after the last"
        );
    }
    assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
    assert_eq!(
        focused(&mut app, focus),
        Some(z),
        "Shift+Tab wraps before the first"
    );
    assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
    assert_eq!(focused(&mut app, focus), Some(h));
    // Other modifiers leave Tab to the system.
    assert!(!app.key_event(KeyEvent::new(Key::Tab, Modifiers { alt: true, ..NONE })));
    assert!(!app.key_event(KeyEvent::new(Key::Tab, Modifiers { ctrl: true, ..NONE })));
    assert_eq!(focused(&mut app, focus), Some(h));
    // The D-pad goes the same way off anything but a field.
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(focused(&mut app, focus), Some(z));
    assert!(app.key_event(KeyEvent::new(Key::Right, NONE)));
    assert_eq!(focused(&mut app, focus), Some(a));
    assert!(app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert_eq!(focused(&mut app, focus), Some(z));
    assert!(app.key_event(KeyEvent::new(Key::Up, NONE)));
    assert_eq!(focused(&mut app, focus), Some(h));
    assert_eq!(taps.get(), 0, "moving taps nothing");
}

#[test]
fn keys_are_unhandled_when_nothing_is_focusable() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let label = cx.text(|| "Nothing to press".into(), style);
            let disabled = cx.element();
            cx.bind_layout(disabled, || sized(40.0, 20.0));
            cx.on_tap(disabled, || {});
            cx.bind_semantics(disabled, || Semantics {
                disabled: true,
                ..Semantics::default()
            });
            o.set(Some(cx.env().focus));
            column(cx, &[label, disabled])
        }
    });
    let focus = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    for (key, mods) in [
        (Key::Tab, NONE),
        (Key::Tab, SHIFT),
        (Key::Up, NONE),
        (Key::Down, NONE),
        (Key::Left, NONE),
        (Key::Right, NONE),
        (Key::Enter, NONE),
        (Key::Char(' '), NONE),
        (Key::Escape, NONE),
    ] {
        assert!(
            !app.key_event(KeyEvent::new(key, mods)),
            "{key:?} goes to the system"
        );
    }
    assert_eq!(focused(&mut app, focus), None);
    assert!(app.frame(SECOND_NS).is_none(), "nothing to repaint");
}

#[test]
fn enter_and_space_click_the_focused_element() {
    let log = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            // A click runs `on_activate` rather than the tap handlers.
            let both = cx.element();
            cx.bind_layout(both, || sized(40.0, 20.0));
            let (l1, l2) = (l.clone(), l.clone());
            cx.on_activate(both, move || l1.borrow_mut().push("activate".into()));
            cx.on_tap(both, move || l2.borrow_mut().push("tap".into()));
            // Without one, the tap handlers at the middle of the painted box.
            let at = cx.element();
            cx.bind_layout(at, || sized(40.0, 20.0));
            let l3 = l.clone();
            cx.on_tap_at(at, move |x, y| l3.borrow_mut().push(format!("at {x} {y}")));
            o.set(Some(([both, at], cx.env().focus, cx.env().press)));
            column(cx, &[both, at])
        }
    });
    let ([both, at], focus, press) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    // Nothing focused: Enter and Space go to the system.
    assert!(!app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert!(!app.key_event(KeyEvent::new(Key::Char(' '), NONE)));

    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focused(&mut app, focus), Some(both));
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Char(' '), NONE)));
    assert_eq!(*log.borrow(), ["activate", "activate"]);
    // A press, as a touch or a service's click writes it.
    assert_eq!(app.update(move || press.get_untracked()), Some(both));
    // With modifiers they are not a click.
    assert!(!app.key_event(KeyEvent::new(Key::Enter, SHIFT)));
    assert!(!app.key_event(KeyEvent::new(
        Key::Char(' '),
        Modifiers { ctrl: true, ..NONE }
    )));

    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(log.borrow().last().map(String::as_str), Some("at 20 10"));
    assert_eq!(app.update(move || press.get_untracked()), Some(at));
}

#[test]
fn focus_ring_follows_key_and_touch_input() {
    let taps = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (o, t) = (out.clone(), taps.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            // Its own colour, round corners.
            let red = tappable(cx, &t);
            cx.bind_visual(red, || Visual::default().radii([6.0; 4]).focus_ring(RED));
            // No colour: black, white when dark.
            let plain = tappable(cx, &t);
            // It shows its focus itself.
            let own = tappable(cx, &t);
            cx.bind_semantics(own, || Semantics {
                focus_ring: false,
                ..Semantics::default()
            });
            let root = column(cx, &[red, plain, own]);
            cx.bind_layout(root, || LayoutStyle {
                direction: Direction::Column,
                padding: framebind_layout::Edges::all(10.0),
                ..LayoutStyle::default()
            });
            o.set(Some(cx.env().focus));
            root
        }
    });
    let focus = out.get().expect("built");
    app.set_viewport(800, 800, 2.0);
    assert!(app.frame(0).is_some());
    assert!(app.take_accessibility_change());

    // A Tab: the ring, 2 dp outside the box (10, 10, 40, 20), 2 dp wide.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let ring = rings(&mut app, SECOND_NS, 2.0);
    assert_eq!(ring.len(), 1);
    assert_eq!(
        ring[0].bounds,
        [6.0 * 2.0, 6.0 * 2.0, 48.0 * 2.0, 28.0 * 2.0]
    );
    assert_eq!(ring[0].border, to_linear_premul(RED));
    assert_eq!(ring[0].radii, [10.0 * 2.0; 4]);
    assert!(app.take_accessibility_change(), "the focus moved");

    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let ring = rings(&mut app, 2 * SECOND_NS, 2.0);
    assert_eq!(ring.len(), 1);
    assert_eq!(ring[0].border, to_linear_premul(Rgba(0, 0, 0, 255)));
    assert_eq!(ring[0].radii, [0.0; 4], "square corners stay square");
    app.take_accessibility_change();
    app.set_system_dark(true);
    let ring = rings(&mut app, 3 * SECOND_NS, 2.0);
    assert_eq!(ring[0].border, to_linear_premul(Rgba(255, 255, 255, 255)));
    assert!(
        !app.take_accessibility_change(),
        "a colour is nothing a service sees"
    );

    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(rings(&mut app, 4 * SECOND_NS, 2.0).is_empty(), "turned off");

    // A touch goes back to touch mode: the focus stays, its ring goes.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(rings(&mut app, 5 * SECOND_NS, 2.0).len(), 1);
    app.take_accessibility_change();
    tap_at(&mut app, 30.0 * 2.0, 20.0 * 2.0);
    assert_eq!(taps.get(), 1);
    assert!(rings(&mut app, 6 * SECOND_NS, 2.0).is_empty());
    assert!(focused(&mut app, focus).is_some());
    assert!(
        !app.take_accessibility_change(),
        "the ring is nothing a service sees"
    );
    // A key a field or the focus does not take leaves touch mode alone.
    assert!(!app.key_event(KeyEvent::new(Key::Escape, NONE)));
    assert!(app.frame(7 * SECOND_NS).is_none());
    // Enter clicks the focused element: back in key mode.
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(taps.get(), 2);
    assert_eq!(rings(&mut app, 8 * SECOND_NS, 2.0).len(), 1);
    // A service's click is no key either.
    let update = tree_of(&mut app);
    let now = focused(&mut app, focus).expect("focused");
    let id = app.a11y_node(now).expect("a node");
    assert!(update.nodes.iter().any(|(n, _)| *n == id));
    assert!(super::act(&mut app, Action::Click, id, None));
    assert!(rings(&mut app, 9 * SECOND_NS, 2.0).is_empty());
}

#[test]
fn floating_tools_of_the_focus_are_skipped() {
    let taps = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (o, t) = (out.clone(), taps.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            // A field's menu: on top, inside the element that has the focus.
            let tool = tappable(cx, &t);
            cx.set_on_top(tool, true);
            let owner = tappable(cx, &t);
            cx.set_children(owner, &[tool]);
            let next = tappable(cx, &t);
            o.set(Some(([owner, tool, next], cx.env().focus)));
            column(cx, &[owner, next])
        }
    });
    let ([owner, tool, next], focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focused(&mut app, focus), Some(owner));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(
        focused(&mut app, focus),
        Some(next),
        "the owner's tool is skipped"
    );
    // From elsewhere it is an element like any other.
    assert!(app.key_event(KeyEvent::new(Key::Tab, SHIFT)));
    assert_eq!(focused(&mut app, focus), Some(tool));
}

#[test]
fn focus_reveals_in_a_scroller() {
    let reveals = Rc::new(std::cell::RefCell::new(Vec::new()));
    let out = Rc::new(Cell::new(None));
    let (o, r) = (out.clone(), reveals.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let taps = Rc::new(Cell::new(0));
            let gap = cx.element();
            cx.bind_layout(gap, || sized(40.0, 90.0));
            let far = tappable(cx, &taps);
            let content = column(cx, &[gap, far]);
            // Taller than the viewport: it overflows rather than shrinks.
            cx.bind_layout(content, || LayoutStyle {
                direction: Direction::Column,
                shrink: 0.0,
                ..LayoutStyle::default()
            });
            let viewport = column(cx, &[content]);
            cx.bind_layout(viewport, || LayoutStyle {
                direction: Direction::Column,
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(viewport, || Visual::default().clip(true));
            cx.on_reveal(viewport, move |top, bottom| {
                r.borrow_mut().push((top, bottom))
            });
            o.set(Some(far));
            column(cx, &[viewport])
        }
    });
    let far = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    // Half shown, it is reached, and its whole box (plus 16 dp) is asked for.
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert!(app.frame(SECOND_NS).is_some());
    assert_eq!(*reveals.borrow(), [(90.0 - 16.0, 110.0 + 16.0)]);
    // Once per move.
    app.set_system_dark(true);
    assert!(app.frame(2 * SECOND_NS).is_some());
    assert_eq!(reveals.borrow().len(), 1);
    let _ = far;
}

/// The nodes that offer `Focus`, in a depth-first walk of `update` from the window.
fn focus_walk(update: &accesskit::TreeUpdate) -> Vec<accesskit::NodeId> {
    fn walk(
        update: &accesskit::TreeUpdate,
        id: accesskit::NodeId,
        out: &mut Vec<accesskit::NodeId>,
    ) {
        let node = &update
            .nodes
            .iter()
            .find(|(n, _)| *n == id)
            .expect("a child is in the update")
            .1;
        if node.supports_action(Action::Focus) {
            out.push(id);
        }
        for &child in node.children() {
            walk(update, child, out);
        }
    }
    let mut out = Vec::new();
    walk(update, super::ROOT, &mut out);
    out
}

#[test]
fn on_top_children_come_after_their_siblings_as_in_the_tree() {
    let taps = Rc::new(Cell::new(0));
    let out = Rc::new(Cell::new(None));
    let (o, t) = (out.clone(), taps.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            // An on-top child that is not its parent's last child.
            let floating = tappable(cx, &t);
            cx.set_on_top(floating, true);
            let inner = tappable(cx, &t);
            let group = column(cx, &[floating, inner]);
            let before = tappable(cx, &t);
            let after = tappable(cx, &t);
            o.set(Some(([before, inner, floating, after], cx.env().focus)));
            column(cx, &[before, group, after])
        }
    });
    let (order, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    let update = tree_of(&mut app);
    let ids: Vec<_> = order
        .iter()
        .map(|&e| app.a11y_node(e).expect("a node"))
        .collect();
    assert_eq!(focus_walk(&update), ids, "the tree hangs it last");
    for &e in &order {
        assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
        assert_eq!(focused(&mut app, focus), Some(e), "Tab follows the tree");
    }
}

#[test]
fn arrows_page_only_a_scroller_along_their_axis() {
    let log = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let taps = Rc::new(Cell::new(0));
            let a = tappable(cx, &taps);
            let inner = column(cx, &[a]);
            cx.on_pan(inner, crate::Axis::Horizontal, |_| {});
            let l1 = l.clone();
            cx.on_scroll_page(inner, move |step| {
                l1.borrow_mut().push(format!("inner {step:?}"));
                true
            });
            let outer = column(cx, &[inner]);
            let l2 = l.clone();
            cx.on_scroll_page(outer, move |step| {
                l2.borrow_mut().push(format!("outer {step:?}"));
                true
            });
            let b = tappable(cx, &taps);
            o.set(Some(([a, b, inner, outer], cx.env().focus, cx.env().press)));
            column(cx, &[outer, b])
        }
    });
    let ([a, b, inner, outer], focus, press) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focused(&mut app, focus), Some(a));
    // Down passes the sideways scroller by and pages the vertical one around it, which
    // counts as a press on it (a shown password elsewhere masks again).
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(app.update(move || press.get_untracked()), Some(outer));
    // Right pages the sideways one; Tab, the nearest of either axis.
    assert!(app.key_event(KeyEvent::new(Key::Right, NONE)));
    assert_eq!(app.update(move || press.get_untracked()), Some(inner));
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(
        *log.borrow(),
        ["outer Forward", "inner Forward", "inner Forward"]
    );
    assert_eq!(focused(&mut app, focus), Some(a), "a page keeps the focus");
    // With no scroller along it, an arrow just moves the focus.
    log.borrow_mut().clear();
    let _ = b;
    assert!(app.key_event(KeyEvent::new(Key::Left, NONE)));
    assert_eq!(*log.borrow(), ["inner Back"]);
}

#[test]
fn a_panicking_page_flushes_then_re_raises() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let taps = Rc::new(Cell::new(0));
            let a = tappable(cx, &taps);
            let scroller = column(cx, &[a]);
            let paged = signal(0);
            let seen = Rc::new(Cell::new(0));
            let s = seen.clone();
            crate::effect(move || s.set(paged.get()));
            let failed = Rc::new(Cell::new(false));
            cx.on_scroll_page(scroller, move |_| {
                paged.set(paged.get_untracked() + 1);
                if !failed.replace(true) {
                    panic!("page failed");
                }
                true
            });
            o.set(Some((seen, paged)));
            column(cx, &[scroller])
        }
    });
    let (seen, paged) = out.take().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.key_event(KeyEvent::new(Key::Tab, NONE))
    }));
    assert!(failed.is_err(), "the panic reaches the caller");
    assert_eq!(seen.get(), 1, "after a flush: the effect saw the write");
    assert!(
        app.key_event(KeyEvent::new(Key::Tab, NONE)),
        "the handler was kept"
    );
    assert_eq!(app.update(move || paged.get_untracked()), 2);
}

#[test]
fn context_key_goes_to_the_nearest_handler_up() {
    let log = Rc::new(std::cell::RefCell::new(Vec::<&'static str>::new()));
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let taps = Rc::new(Cell::new(0));
            let inside = tappable(cx, &taps);
            let owner = column(cx, &[inside]);
            let l1 = l.clone();
            cx.on_context_key(owner, move || l1.borrow_mut().push("owner"));
            let disabled = signal(false);
            cx.bind_semantics(owner, move || Semantics {
                disabled: disabled.get(),
                ..Semantics::default()
            });
            let alone = tappable(cx, &taps);
            o.set(Some((inside, alone, disabled, cx.env().focus)));
            column(cx, &[owner, alone])
        }
    });
    let (inside, alone, disabled, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    // Nothing focused: the system's.
    assert!(!app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    app.update(move || focus.set(Some(inside)));
    assert!(app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    assert!(app.key_event(KeyEvent::new(Key::ContextMenu, SHIFT)));
    assert_eq!(*log.borrow(), ["owner", "owner"], "kept after it ran");
    // A held key calls it once.
    let held = crate::KeyEvent {
        repeat: true,
        ..crate::KeyEvent::new(Key::ContextMenu, NONE)
    };
    assert!(app.key_event(held));
    assert_eq!(log.borrow().len(), 2);
    // Not on a disabled owner, nor from where none is up.
    app.update(move || disabled.set(true));
    assert!(!app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    app.update(move || disabled.set(false));
    app.update(move || focus.set(Some(alone)));
    assert!(!app.key_event(KeyEvent::new(Key::ContextMenu, NONE)));
    assert_eq!(log.borrow().len(), 2);
}

#[test]
fn ring_stays_under_a_covering_on_top_layer() {
    const LAYER: Rgba = Rgba(0, 120, 0, 255);
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let taps = Rc::new(Cell::new(0));
            let a = tappable(cx, &taps);
            cx.bind_visual(a, || Visual::default().focus_ring(RED));
            // A sheet on top of everything, over `a` and its ring.
            let layer = cx.element();
            cx.set_on_top(layer, true);
            cx.bind_layout(layer, || LayoutStyle {
                position: framebind_layout::Position::Absolute,
                width: Dimension::Dp(200.0),
                height: Dimension::Dp(200.0),
                ..LayoutStyle::default()
            });
            cx.bind_visual(layer, || Visual::default().background(LAYER));
            let root = column(cx, &[a, layer]);
            cx.bind_layout(root, || LayoutStyle {
                direction: Direction::Column,
                padding: framebind_layout::Edges::all(10.0),
                ..LayoutStyle::default()
            });
            o.set(Some(a));
            root
        }
    });
    let _ = out.get().expect("built");
    app.set_viewport(400, 400, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    let frame = app.frame(SECOND_NS).expect("the ring repaints");
    let quads = testing::instances(&frame.scene).quads;
    let ring = quads
        .iter()
        .position(|q| q.fill[3] == 0.0 && q.border == to_linear_premul(RED))
        .expect("a ring");
    let layer = quads
        .iter()
        .position(|q| q.fill == to_linear_premul(LAYER))
        .expect("the layer");
    assert!(ring < layer, "the layer covers the ring: {ring} < {layer}");
}

#[test]
fn a_disabled_scroller_on_the_other_axis_does_not_block_paging() {
    let log = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let out = Rc::new(Cell::new(None));
    let (o, l) = (out.clone(), log.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let taps = Rc::new(Cell::new(0));
            let a = tappable(cx, &taps);
            // A disabled carousel inside a vertical scroller.
            let carousel = column(cx, &[a]);
            cx.on_pan(carousel, crate::Axis::Horizontal, |_| {});
            let l1 = l.clone();
            cx.on_scroll_page(carousel, move |_| {
                l1.borrow_mut().push("carousel".to_owned());
                true
            });
            cx.bind_semantics(carousel, || Semantics {
                disabled: true,
                ..Semantics::default()
            });
            let outer = column(cx, &[carousel]);
            let l2 = l.clone();
            cx.on_scroll_page(outer, move |step| {
                l2.borrow_mut().push(format!("outer {step:?}"));
                true
            });
            let b = tappable(cx, &taps);
            o.set(Some((a, cx.env().focus)));
            column(cx, &[outer, b])
        }
    });
    let (a, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    assert_eq!(focused(&mut app, focus), Some(a));
    assert!(app.key_event(KeyEvent::new(Key::Down, NONE)));
    assert_eq!(*log.borrow(), ["outer Forward"]);
    // Along its own axis it is disabled: no page, the focus just moves.
    assert!(app.key_event(KeyEvent::new(Key::Right, NONE)));
    assert_eq!(log.borrow().len(), 1);
    assert_ne!(focused(&mut app, focus), Some(a));
}

#[test]
fn enter_reaches_a_new_element_but_not_a_culled_one() {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let taps = Rc::new(Cell::new(0));
    let t = taps.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            // A clip with a tappable box past its edge: never painted.
            let culled = tappable(cx, &t);
            let clip = column(cx, &[culled]);
            cx.bind_layout(clip, || sized(40.0, 20.0));
            cx.bind_visual(clip, || Visual::default().clip(true));
            cx.bind_transform(clip, || Transform::translate(0.0, 30.0));
            let root = column(cx, &[clip]);
            o.set(Some((root, culled, cx.env().focus)));
            root
        }
    });
    let (root, culled, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    app.update(move || focus.set(Some(culled)));
    assert!(
        !app.key_event(KeyEvent::new(Key::Enter, NONE)),
        "culled: not on screen"
    );
    assert_eq!(taps.get(), 0);
    // Made after the paint, under the shown root: Enter clicks it before it is painted.
    let t = taps.clone();
    let fresh = app.with_cx(move |cx| {
        let fresh = tappable(cx, &t);
        let clip = cx.tree.borrow().elements.get(root).map(|r| r.children[0]);
        cx.set_children(root, &[clip.expect("the clip"), fresh]);
        fresh
    });
    app.update(move || focus.set(Some(fresh)));
    assert!(app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(taps.get(), 1);
    // Hidden, it is not shown, painted or not.
    app.with_cx(move |cx| {
        cx.bind_semantics(fresh, || Semantics {
            hidden: true,
            ..Semantics::default()
        })
    });
    assert!(!app.key_event(KeyEvent::new(Key::Enter, NONE)));
    assert_eq!(taps.get(), 1);
}

/// An app whose `wire` makes a focusable element (returned) with a handler that writes the
/// signal it gets and then panics with a [`Bomb`]; an effect panics on that write. `focus`
/// focuses the element, then `key` is sent: the handler's panic, the first, comes back. Its
/// payload, dropped while the effect's panic unwound, would abort the process.
fn key_whose_handler_and_effect_panic(
    wire: impl FnOnce(&mut BuildCx, Signal<u32>) -> ElementId + 'static,
    focus_by_tab: bool,
    key: Key,
) {
    let out = Rc::new(Cell::new(None));
    let o = out.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let written = signal(0);
            crate::effect(move || {
                if written.get() != 0 {
                    panic!("the effect panics");
                }
            });
            let e = wire(cx, written);
            o.set(Some((e, cx.env().focus)));
            column(cx, &[e])
        }
    });
    let (e, focus) = out.get().expect("built");
    app.set_viewport(400, 600, 1.0);
    assert!(app.frame(0).is_some());
    if focus_by_tab {
        assert!(app.key_event(KeyEvent::new(Key::Tab, NONE)));
    } else {
        app.update(move || focus.set(Some(e)));
    }
    let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.key_event(KeyEvent::new(key, NONE))
    }));
    let payload = failed.expect_err("a panic is re-raised");
    assert!(payload.is::<Bomb>(), "the handler's, the first");
    // Its drop panics by design.
    std::mem::forget(payload);
}

#[test]
fn a_page_panic_wins_over_an_effect_panic_of_its_flush() {
    key_whose_handler_and_effect_panic(
        |cx, written| {
            let taps = Rc::new(Cell::new(0));
            let a = tappable(cx, &taps);
            let scroller = column(cx, &[a]);
            cx.on_scroll_page(scroller, move |_| {
                written.set(1);
                std::panic::panic_any(Bomb::new())
            });
            scroller
        },
        true,
        Key::Tab,
    );
}

#[test]
fn a_key_click_panic_wins_over_an_effect_panic_of_its_flush() {
    key_whose_handler_and_effect_panic(
        |cx, written| {
            let e = cx.element();
            cx.bind_layout(e, || sized(40.0, 20.0));
            cx.on_tap(e, move || {
                written.set(1);
                std::panic::panic_any(Bomb::new())
            });
            e
        },
        false,
        Key::Enter,
    );
}

#[test]
fn a_context_key_panic_wins_over_an_effect_panic_of_its_flush() {
    key_whose_handler_and_effect_panic(
        |cx, written| {
            let taps = Rc::new(Cell::new(0));
            let e = tappable(cx, &taps);
            cx.on_context_key(e, move || {
                written.set(1);
                std::panic::panic_any(Bomb::new())
            });
            e
        },
        false,
        Key::ContextMenu,
    );
}
