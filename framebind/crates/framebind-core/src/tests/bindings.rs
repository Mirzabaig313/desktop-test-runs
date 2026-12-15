//! Bindings that replace each other, element handles tied to their app, and the binding
//! lifetime check.

use crate::testing;
use std::cell::Cell;
use std::rc::Rc;

use super::{
    CARD, EDGE, Log, entries, filled, note, one_child, painter, placed, sized, slot, take, tap_at,
};
use crate::{App, BuildCx, ElementId, Semantics, Signal, Transform, create_scope, signal};

#[test]
fn a_later_binding_replaces_the_earlier_one() {
    let log: Log = Rc::default();
    let l = log.clone();
    let made = slot::<(ElementId, Signal<u32>)>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let e = cx.element();
            let v = signal(0_u32);
            for n in [1, 2] {
                let w = if n == 1 { 10.0 } else { 20.0 };
                let (a, b, c, d) = (l.clone(), l.clone(), l.clone(), l.clone());
                cx.bind_layout(e, move || {
                    v.get();
                    note(&a, &format!("layout {n}"));
                    placed(0.0, 0.0, w, w)
                });
                cx.bind_visual(e, move || {
                    v.get();
                    note(&b, &format!("visual {n}"));
                    filled(if n == 1 { CARD } else { EDGE })
                });
                cx.bind_transform(e, move || {
                    v.get();
                    note(&c, &format!("transform {n}"));
                    Transform::translate(w, 0.0)
                });
                cx.bind_pass_through(e, move || {
                    v.get();
                    note(&d, &format!("pass {n}"));
                    n == 1
                });
            }
            cx.set_children(root, &[e]);
            m.set(Some((e, v)));
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let (e, v) = take(&made);
    log.borrow_mut().clear();
    app.update(|| v.set(1));
    assert_eq!(
        entries(&log),
        ["layout 2", "visual 2", "transform 2", "pass 2"],
        "only the later bindings run"
    );
    let i = testing::instances(&app.frame(0).expect("frame").scene);
    assert_eq!(i.quads.len(), 1);
    assert_eq!(i.quads[0].bounds, [0.0, 0.0, 20.0, 20.0]);
    assert_eq!(i.quads[0].fill, super::lin(EDGE));
    assert_eq!(app.layout_of(e).map(|f| f.w), Some(20.0));
    // The later pass-through binding said no: the element is hit.
    let log2: Log = Rc::default();
    let l2 = log2.clone();
    app.with_cx(|cx| cx.on_tap(e, move || note(&l2, "tap")));
    tap_at(&mut app, 5.0, 5.0);
    assert_eq!(entries(&log2), ["tap"]);
}

#[test]
fn an_element_handle_is_refused_by_another_app() {
    let (_a, x) = one_child(10.0);
    let (mut b, y) = one_child(30.0);
    // Built alike, so the two handles name the same slot of their arenas.
    assert_ne!(x, y, "handles from two apps differ");
    assert_eq!(b.layout_of(x), None, "another app's handle finds nothing");
    assert_eq!(b.layout_of(y).map(|f| f.w), Some(30.0));
    let ran = Rc::new(Cell::new(false));
    let r = ran.clone();
    b.with_cx(|cx| {
        cx.bind_layout(x, move || {
            r.set(true);
            sized(99.0, 99.0)
        });
        cx.set_children(x, &[y]);
    });
    b.frame(1);
    assert!(!ran.get(), "a binding on another app's element never runs");
    assert_eq!(b.layout_of(y).map(|f| f.w), Some(30.0), "y is untouched");
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "a semantics binding read a signal that its element outlives")]
fn a_semantics_binding_reading_a_shorter_lived_signal_asserts() {
    let _app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            // A scope below the root's, as a handler's call or a disposable section is.
            let shorter = create_scope(None);
            let label = shorter.run(|| signal("Notes".to_owned()));
            cx.bind_semantics(root, move || Semantics {
                label: Some(label.get()),
                ..Semantics::default()
            });
            root
        }
    });
}

#[test]
fn a_semantics_binding_reading_lasting_signals_passes() {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let dark = cx.env().dark;
            // Made in the root's own scope: it lives exactly as long.
            let label = signal("Notes".to_owned());
            cx.bind_semantics(root, move || {
                // Made in the binding's own run: it goes with the run.
                let inner = signal(1_u32);
                Semantics {
                    label: Some(format!("{} {} {}", label.get(), dark.get(), inner.get())),
                    ..Semantics::default()
                }
            });
            root
        }
    });
    app.set_system_dark(true);
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("frame");
}
