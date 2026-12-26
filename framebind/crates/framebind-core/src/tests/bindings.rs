//! Bindings that replace each other, element handles tied to their app, and the binding
//! lifetime check.

use crate::testing;
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use super::{
    CARD, EDGE, Log, entries, filled, note, one_child, painter, placed, sized, slot, take, tap_at,
};
use crate::{
    App, BuildCx, ElementId, Scope, Semantics, Signal, Transform, create_scope, on_cleanup, signal,
};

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

#[test]
fn a_binding_that_panics_first_replaces_nothing() {
    let log: Log = Rc::default();
    let l = log.clone();
    let made = slot::<Signal<u32>>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let e = cx.element();
            let v = signal(0_u32);
            let a = l.clone();
            cx.bind_visual(e, move || {
                v.get();
                note(&a, "first");
                filled(CARD)
            });
            let before = Scope::current();
            let panicked = catch_unwind(AssertUnwindSafe(|| {
                cx.bind_visual(e, || panic!("in a binding's first run"));
            }));
            assert!(panicked.is_err());
            assert_eq!(Scope::current(), before);
            m.set(Some(v));
            e
        }
    });
    let v = take(&made);
    log.borrow_mut().clear();
    app.update(|| v.set(1));
    assert_eq!(entries(&log), ["first"], "the earlier binding still runs");
}

#[test]
fn an_element_whose_scope_is_gone_takes_no_binding() {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let scope = create_scope(None);
            let e = scope.run(|| {
                let e = cx.element();
                // Runs first and drops the cleanup that removes `e`: `e` outlives its scope.
                on_cleanup(|| panic!("in a cleanup"));
                e
            });
            assert!(catch_unwind(AssertUnwindSafe(|| scope.dispose())).is_err());
            assert!(!scope.is_alive());
            cx.bind_visual(e, || unreachable!("bound in a scope that is gone"));
            root
        }
    });
    app.update(|| ());
}

#[test]
fn a_binding_may_dispose_its_elements_scope() {
    let made = slot::<(Scope, Signal<u32>)>();
    let m = made.clone();
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let scope = create_scope(None);
            let v = signal(0_u32);
            let e = scope.run(|| cx.element());
            cx.bind_visual(e, move || {
                v.get();
                r.set(r.get() + 1);
                scope.dispose();
                filled(CARD)
            });
            // `e` is gone: the binding below never runs.
            cx.bind_visual(e, || unreachable!("bound to a removed element"));
            m.set(Some((scope, v)));
            root
        }
    });
    let (scope, v) = take(&made);
    app.update(|| {
        assert!(!scope.is_alive());
        v.set(1);
    });
    assert_eq!(runs.get(), 1, "the binding went with its element");
}

#[test]
fn a_children_binding_may_replace_itself() {
    let made = slot::<Signal<u32>>();
    let m = made.clone();
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let v = signal(0_u32);
            let (a, b) = (l.clone(), l.clone());
            cx.bind_children(root, move |cx| {
                note(&a, "outer");
                if v.get() == 0 {
                    return Vec::new();
                }
                let b = b.clone();
                cx.bind_keyed_children(
                    root,
                    move || vec![v.get()],
                    move |cx, key| {
                        note(&b, &format!("row {key}"));
                        cx.element()
                    },
                );
                Vec::new()
            });
            m.set(Some(v));
            root
        }
    });
    let v = take(&made);
    app.update(|| v.set(1));
    app.update(|| v.set(2));
    assert_eq!(entries(&log), ["outer", "outer", "row 1", "row 2"]);
    assert_eq!(app.live_elements(), 2, "the root and row 2");
}

#[test]
fn a_panicking_row_is_built_again() {
    let made = slot::<(Signal<Vec<u32>>, Signal<bool>)>();
    let m = made.clone();
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let keys = signal(vec![1_u32]);
            let fails = signal(true);
            let l = l.clone();
            cx.bind_keyed_children(
                root,
                move || keys.get(),
                move |cx, &key| {
                    let gone = l.clone();
                    on_cleanup(move || note(&gone, &format!("gone {key}")));
                    let e = cx.element();
                    if key == 2 && fails.get_untracked() {
                        panic!("half a row");
                    }
                    note(&l, &format!("built {key}"));
                    e
                },
            );
            m.set(Some((keys, fails)));
            root
        }
    });
    let (keys, fails) = take(&made);
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        app.update(|| keys.set(vec![2, 1]));
    }));
    assert!(panicked.is_err());
    assert_eq!(entries(&log), ["built 1", "gone 2"]);
    app.update(|| {
        fails.set(false);
        keys.set(vec![2, 1, 2]);
    });
    assert_eq!(entries(&log), ["built 1", "gone 2", "built 2"]);
    app.update(|| keys.set(vec![2]));
    assert_eq!(entries(&log), ["built 1", "gone 2", "built 2", "gone 1"]);
    assert_eq!(app.live_elements(), 2);
}
