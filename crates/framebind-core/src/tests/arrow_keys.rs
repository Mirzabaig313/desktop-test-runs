//! The arrows a container takes ([`BuildCx::on_arrow_key`]), the places [`move_focus`] knows, a
//! pinned element's place in the order, and a handle bound twice.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::{FRAME_NS, INK, painter, sized, slot, take};
use crate::{
    App, BuildCx, ElementId, Env, FocusHandle, FocusTo, Key, KeyEvent, Modifiers, Role, Semantics,
    Signal, Visual, move_focus, move_focus_or_else, signal,
};

/// A tappable box 100 x 40 dp.
fn tappable(cx: &mut BuildCx) -> ElementId {
    let e = cx.element();
    cx.bind_layout(e, || sized(100.0, 40.0));
    cx.bind_visual(e, || Visual::default().background(INK));
    cx.on_tap(e, || {});
    e
}

#[derive(Clone, Copy)]
struct Ids {
    env: Env,
    before: ElementId,
    container: ElementId,
    /// Two children of the container, each with two boxes, and one that holds a focus group.
    cells: [ElementId; 3],
    boxes: [ElementId; 6],
    after: ElementId,
    hidden: Signal<bool>,
}

struct Rig {
    app: App,
    ids: Ids,
    /// What the container was asked, and whether it takes the keys.
    log: Rc<RefCell<Vec<(Key, ElementId)>>>,
    takes: Rc<Cell<bool>>,
}

fn rig() -> Rig {
    let (made, log, takes) = (
        slot::<Ids>(),
        Rc::<RefCell<Vec<(Key, ElementId)>>>::default(),
        Rc::new(Cell::new(true)),
    );
    let (m, l, t) = (made.clone(), log.clone(), takes.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let hidden = signal(false);
            let root = cx.element();
            let before = tappable(cx);
            let container = cx.element();
            let boxes: [ElementId; 6] = std::array::from_fn(|_| tappable(cx));
            let cells: [ElementId; 3] = std::array::from_fn(|i| {
                let cell = cx.element();
                cx.set_children(cell, &boxes[2 * i..2 * i + 2]);
                cell
            });
            cx.set_focus_group(cells[2], true);
            cx.set_children(container, &cells);
            cx.bind_semantics(cells[0], move || Semantics {
                role: Role::Group,
                hidden: hidden.get(),
                ..Semantics::default()
            });
            let (log, takes) = (l.clone(), t.clone());
            cx.on_arrow_key(container, move |key, child| {
                log.borrow_mut().push((key, child));
                takes.get()
            });
            let after = tappable(cx);
            cx.set_children(root, &[before, container, after]);
            m.set(Some(Ids {
                env: cx.env(),
                before,
                container,
                cells,
                boxes,
                after,
                hidden,
            }));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("the first frame");
    Rig {
        app,
        ids: take(&made),
        log,
        takes,
    }
}

impl Rig {
    fn focused(&mut self) -> Option<ElementId> {
        let focus = self.ids.env.focus;
        self.app.update(|| focus.get_untracked())
    }

    fn focus(&mut self, e: ElementId) {
        let focus = self.ids.env.focus;
        self.app.update(|| focus.set(Some(e)));
        self.log.borrow_mut().clear();
    }

    fn key(&mut self, key: Key) -> Vec<(Key, ElementId)> {
        self.app.key_event(KeyEvent::new(key, Modifiers::default()));
        std::mem::take(&mut *self.log.borrow_mut())
    }

    /// Where the focus is after a request for `to`.
    fn moved(&mut self, to: FocusTo) -> Option<ElementId> {
        self.app.update(|| move_focus(to));
        self.focused()
    }
}

#[test]
fn a_container_hears_arrows_with_its_child() {
    let mut r = rig();
    let Ids { cells, boxes, .. } = r.ids;
    r.focus(boxes[3]);
    for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
        assert_eq!(r.key(key), [(key, cells[1])]);
        assert_eq!(r.focused(), Some(boxes[3]), "taken: it moves nothing");
    }
    // Refused, the focus moves on in its order. Tab never comes.
    r.takes.set(false);
    assert_eq!(r.key(Key::Up).len(), 1);
    assert_eq!(r.focused(), Some(boxes[2]));
    assert!(r.key(Key::Tab).is_empty());
    assert_eq!(r.focused(), Some(boxes[3]));
}

#[test]
fn arrows_outside_or_in_a_group_stay_away() {
    let mut r = rig();
    let Ids { boxes, before, .. } = r.ids;
    // A focus group in a child keeps its arrows.
    r.focus(boxes[4]);
    assert!(r.key(Key::Right).is_empty());
    assert_eq!(r.focused(), Some(boxes[5]));
    r.focus(before);
    assert!(r.key(Key::Down).is_empty(), "from outside");
    assert_eq!(r.focused(), Some(boxes[0]));
}

#[test]
fn move_focus_finds_each_place() {
    let mut r = rig();
    let Ids {
        cells,
        boxes,
        before,
        after,
        container,
        hidden,
        ..
    } = r.ids;
    r.focus(boxes[1]);
    assert_eq!(r.moved(FocusTo::NextIn(container)), Some(boxes[2]));
    assert_eq!(r.moved(FocusTo::PreviousIn(container)), Some(boxes[1]));
    assert_eq!(r.moved(FocusTo::After(container)), Some(after));
    assert_eq!(r.moved(FocusTo::Before(container)), Some(before));
    // Round an end, as Tab goes.
    assert_eq!(r.moved(FocusTo::After(after)), Some(before));
    assert_eq!(
        r.moved(FocusTo::FirstIn(vec![cells[1], cells[0]])),
        Some(boxes[2])
    );
    // Nothing there: the focus stays.
    assert_eq!(r.moved(FocusTo::FirstIn(Vec::new())), Some(boxes[2]));
    let update = r.ids.hidden;
    r.app.update(|| update.set(true));
    assert!(r.app.update(|| hidden.get_untracked()));
    let first = FocusTo::FirstIn(vec![cells[0]]);
    assert_eq!(r.moved(first), Some(boxes[2]), "hidden");
    let either = FocusTo::FirstIn(vec![cells[0], cells[1]]);
    r.focus(after);
    assert_eq!(r.moved(either), Some(boxes[2]), "passed over");
}

#[test]
fn a_request_that_finds_nothing_falls_back() {
    let mut r = rig();
    let Ids { cells, boxes, .. } = r.ids;
    r.focus(boxes[1]);
    let ran = Rc::new(Cell::new(0));
    // Found: the fallback never runs.
    let n = ran.clone();
    r.app.update(move || {
        move_focus_or_else(FocusTo::FirstIn(vec![cells[1]]), move || n.set(n.get() + 1));
    });
    assert_eq!((r.focused(), ran.get()), (Some(boxes[2]), 0));
    // Nothing there, five times over: more than the rounds a flush gives a bad focus.
    fn after(times: u32, ran: Rc<Cell<u32>>, last: ElementId) {
        move_focus_or_else(FocusTo::FirstIn(Vec::new()), move || {
            ran.set(ran.get() + 1);
            if times > 1 {
                after(times - 1, ran, last);
            } else {
                move_focus(FocusTo::FirstIn(vec![last]));
            }
        });
    }
    let n = ran.clone();
    r.app.update(move || after(5, n, cells[0]));
    assert_eq!((r.focused(), ran.get()), (Some(boxes[0]), 5));
    // One that never ends does, for this flush.
    fn forever(ran: Rc<Cell<u32>>) {
        move_focus_or_else(FocusTo::FirstIn(Vec::new()), move || {
            ran.set(ran.get() + 1);
            forever(ran);
        });
    }
    ran.set(0);
    let n = ran.clone();
    r.app.update(move || forever(n));
    assert!((32..=40).contains(&ran.get()), "{}", ran.get());
    // Replaced: neither runs.
    ran.set(100);
    r.app
        .update(|| move_focus(FocusTo::FirstIn(vec![cells[1]])));
    assert_eq!((r.focused(), ran.get()), (Some(boxes[2]), 100));
}

/// Three boxes in a row, the last pinned: it is first in the order and in the tree, and going back
/// from it leaves it.
#[test]
fn a_pinned_element_is_read_first() {
    let made = slot::<([ElementId; 3], Env)>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let boxes: [ElementId; 3] = std::array::from_fn(|i| {
                let e = tappable(cx);
                cx.bind_semantics(e, move || Semantics {
                    role: Role::Button,
                    label: Some(format!("Box {i}")),
                    ..Semantics::default()
                });
                e
            });
            cx.set_pinned(boxes[2], true);
            cx.set_children(root, &boxes);
            m.set(Some((boxes, cx.env())));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("the first frame");
    let (boxes, env) = take(&made);
    for want in [boxes[2], boxes[0], boxes[1], boxes[2]] {
        app.key_event(KeyEvent::new(Key::Down, Modifiers::default()));
        assert_eq!(app.update(|| env.focus.get_untracked()), Some(want));
    }
    let u = app.accessibility_tree();
    let named = |id| {
        u.nodes
            .iter()
            .find(|(n, _)| *n == id)
            .and_then(|(_, n)| n.label())
    };
    let parent = u.nodes.iter().find(|(_, n)| n.children().len() == 3);
    let names: Vec<_> = parent
        .expect("the root")
        .1
        .children()
        .iter()
        .map(|&c| named(c))
        .collect();
    assert_eq!(names, [Some("Box 2"), Some("Box 0"), Some("Box 1")]);
}

#[test]
fn a_handle_goes_back_to_the_element_before() {
    let made = slot::<([ElementId; 2], FocusHandle, Signal<bool>, Env)>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let (handle, second) = (FocusHandle::new(), signal(true));
            let root = cx.element();
            let own = tappable(cx);
            cx.bind_focus_handle(own, &handle);
            let holder = cx.element();
            let m = m.clone();
            let env = cx.env();
            cx.bind_children(holder, move |cx| {
                if !second.get() {
                    return Vec::new();
                }
                let copy = tappable(cx);
                cx.bind_focus_handle(copy, &handle);
                m.set(Some(([own, copy], handle, second, env)));
                vec![copy]
            });
            cx.set_children(root, &[own, holder]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(FRAME_NS).expect("the first frame");
    let ([own, copy], handle, second, env) = take(&made);
    app.update(|| handle.focus());
    assert_eq!(app.update(|| env.focus.get_untracked()), Some(copy));
    app.update(|| second.set(false));
    assert_eq!(app.update(|| env.focus.get_untracked()), None);
    app.update(|| handle.focus());
    assert_eq!(app.update(|| env.focus.get_untracked()), Some(own));
}
