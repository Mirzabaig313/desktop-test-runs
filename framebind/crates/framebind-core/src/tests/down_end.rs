//! `BuildCx::on_down_and_end`: an element that swallowed a touch at its down hears that touch end
//! once.

use std::cell::Cell;
use std::rc::Rc;

use super::{Log, down, entries, mv, painter, placed, slot, take, up};
use crate::{
    App, Axis, BuildCx, ElementId, PointerEvent, PointerPhase, Scope, Signal, create_scope,
};

/// Which boxes swallow a touch at their `on_down`.
#[derive(Clone, Default)]
struct Swallow {
    list: Rc<Cell<bool>>,
    pager: Rc<Cell<bool>>,
}

struct Built {
    app: App,
    log: Log,
    swallow: Swallow,
    press: Signal<Option<ElementId>>,
    row: ElementId,
}

/// Logs the end and the pan events of `name`, which swallows while `swallows`.
fn wire(
    cx: &mut BuildCx,
    e: ElementId,
    name: &'static str,
    axis: Axis,
    swallows: &Rc<Cell<bool>>,
    log: &Log,
) {
    let (s, l) = (swallows.clone(), log.clone());
    cx.on_down_and_end(
        e,
        move || s.get(),
        move || l.borrow_mut().push(format!("{name} end")),
    );
    let l = log.clone();
    cx.on_pan(e, axis, move |p| {
        l.borrow_mut().push(format!("{name} pan {:?}", p.phase))
    });
}

/// A 400 × 800 dp list holds a 400 × 300 dp pager at 100 dp, which holds a tappable 400 × 100 dp
/// row at 100 dp.
fn built() -> Built {
    let log: Log = Rc::default();
    let swallow = Swallow::default();
    let parts = slot::<(Signal<Option<ElementId>>, ElementId)>();
    let (l, s, p) = (log.clone(), swallow.clone(), parts.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let list = cx.element();
            cx.bind_layout(list, || placed(0.0, 0.0, 400.0, 800.0));
            wire(cx, list, "list", Axis::Vertical, &s.list, &l);
            let pager = cx.element();
            cx.bind_layout(pager, || placed(0.0, 100.0, 400.0, 300.0));
            wire(cx, pager, "pager", Axis::Horizontal, &s.pager, &l);
            let row = cx.element();
            cx.bind_layout(row, || placed(0.0, 100.0, 400.0, 100.0));
            let lt = l.clone();
            cx.on_tap(row, move || lt.borrow_mut().push("row tap".to_owned()));
            cx.set_children(pager, &[row]);
            cx.set_children(list, &[pager]);
            p.set(Some((cx.env().press, row)));
            list
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    let (press, row) = take(&parts);
    Built {
        app,
        log,
        swallow,
        press,
        row,
    }
}

impl Built {
    fn pressed(&mut self) -> Option<ElementId> {
        let press = self.press;
        self.app.update(move || press.get_untracked())
    }
}

/// In the row, the pager and the list.
const ON_ROW: (f32, f32) = (200.0, 250.0);

#[test]
fn down_end_follows_up_of_swallowed_touch() {
    let mut b = built();
    b.swallow.list.set(true);
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    assert!(entries(&b.log).is_empty(), "nothing before the lift");
    b.app.pointer(up(0, ON_ROW.0, ON_ROW.1));
    assert_eq!(entries(&b.log), ["list end"], "once, and no tap");
    b.swallow.list.set(false);
    b.log.borrow_mut().clear();
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(up(0, ON_ROW.0, ON_ROW.1));
    assert_eq!(entries(&b.log), ["row tap"]);
}

#[test]
fn down_end_follows_cancel_of_swallowed_touch() {
    let mut b = built();
    b.swallow.list.set(true);
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(PointerEvent::touch(
        PointerPhase::Cancel,
        0,
        ON_ROW.0,
        ON_ROW.1,
        0,
    ));
    assert_eq!(entries(&b.log), ["list end"]);
    // A `Down` over a lost `Up` ends it too.
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(PointerEvent::cancel(0));
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.swallow.list.set(false);
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(up(0, ON_ROW.0, ON_ROW.1));
    assert_eq!(
        entries(&b.log),
        ["list end", "list end", "list end", "row tap"]
    );
}

#[test]
fn own_pan_claim_gets_no_down_end() {
    let mut b = built();
    b.swallow.list.set(true);
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(mv(0, ON_ROW.0, ON_ROW.1 - 40.0));
    b.app.pointer(up(0, ON_ROW.0, ON_ROW.1 - 40.0));
    assert_eq!(entries(&b.log), ["list pan Start", "list pan End"]);
}

#[test]
fn another_pans_claim_ends_the_swallowed_touch() {
    let mut b = built();
    b.swallow.list.set(true);
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(mv(0, ON_ROW.0 - 40.0, ON_ROW.1));
    assert_eq!(entries(&b.log), ["list end", "pager pan Start"]);
    b.app.pointer(up(0, ON_ROW.0 - 40.0, ON_ROW.1));
    assert_eq!(
        entries(&b.log),
        ["list end", "pager pan Start", "pager pan End"]
    );
}

#[test]
fn only_swallowers_hear_down_end() {
    let mut b = built();
    b.swallow.pager.set(true);
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(up(0, ON_ROW.0, ON_ROW.1));
    assert_eq!(entries(&b.log), ["pager end"]);
    b.log.borrow_mut().clear();
    b.swallow.list.set(true);
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(up(0, ON_ROW.0, ON_ROW.1));
    assert_eq!(entries(&b.log), ["pager end", "list end"]);
    b.swallow.pager.set(false);
    b.swallow.list.set(false);
    b.log.borrow_mut().clear();
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    b.app.pointer(mv(0, ON_ROW.0, ON_ROW.1 - 40.0));
    b.app.pointer(up(0, ON_ROW.0, ON_ROW.1 - 40.0));
    assert_eq!(entries(&b.log), ["list pan Start", "list pan End"]);
}

/// As a tap's lift does.
#[test]
fn swallowed_lift_leaves_the_press() {
    let mut b = built();
    let row = b.row;
    b.swallow.list.set(true);
    b.app.pointer(down(0, ON_ROW.0, ON_ROW.1));
    assert_eq!(b.pressed(), Some(row), "written at the down");
    b.app.pointer(up(0, ON_ROW.0, ON_ROW.1));
    assert_eq!(b.pressed(), Some(row), "kept at the lift");
}

#[test]
fn removed_swallower_hears_no_end() {
    let log: Log = Rc::default();
    let scope = slot::<Scope>();
    let (l, s) = (log.clone(), scope.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || placed(0.0, 0.0, 400.0, 800.0));
            let child = create_scope(None);
            s.set(Some(child));
            let list = child.run(|| {
                let e = cx.element();
                cx.bind_layout(e, || placed(0.0, 0.0, 400.0, 800.0));
                let l = l.clone();
                cx.on_down_and_end(e, || true, move || l.borrow_mut().push("end".to_owned()));
                e
            });
            cx.set_children(root, &[list]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    app.pointer(down(0, 200.0, 200.0));
    let child = take(&scope);
    app.update(|| child.dispose());
    app.frame(0).expect("the removal repaints");
    app.pointer(up(0, 200.0, 200.0));
    assert!(entries(&log).is_empty(), "{:?}", entries(&log));
    app.pointer(down(0, 200.0, 200.0));
    app.pointer(up(0, 200.0, 200.0));
    assert!(entries(&log).is_empty());
}

#[test]
fn disabled_swallower_still_hears_its_end() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let e = cx.element();
            cx.bind_layout(e, || placed(0.0, 0.0, 400.0, 800.0));
            cx.bind_enabled(e, crate::signal(false));
            let l = l.clone();
            cx.on_down_and_end(e, || true, move || l.borrow_mut().push("end".to_owned()));
            e
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
    app.pointer(down(0, 200.0, 200.0));
    app.pointer(up(0, 200.0, 200.0));
    assert_eq!(entries(&log), ["end"]);
}
