//! The reactive core as an [`App`] uses it: the scopes handlers run in, the scopes children are
//! built in, and runtimes nested inside a handler.

use std::cell::Cell;
use std::rc::Rc;

use framebind_text::{Font, TextPainter};

use crate::{
    App, BuildCx, Dimension, LayoutStyle, PointerEvent, PointerPhase, Signal, after, create_scope,
    effect, memo, signal,
};

const FONT: &[u8] = include_bytes!("../../../../../website/public/pdf-fonts/MPLUS1p-Regular.ttf");

const MS: i64 = 1_000_000;

fn painter() -> TextPainter {
    TextPainter::new(Font::from_bytes(FONT.to_vec(), 0).expect("fixture font parses"))
}

/// An app whose 100 × 100 dp root calls `on_tap` when tapped. The first frame, at 0, is drawn.
fn tap_app(on_tap: impl FnMut() + 'static) -> App {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            cx.on_tap(root, on_tap);
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    assert!(app.frame(0).is_some(), "the first frame is drawn");
    app
}

fn tap(app: &mut App, down_ns: i64, up_ns: i64) {
    app.pointer(PointerEvent::touch(
        PointerPhase::Down,
        0,
        50.0,
        50.0,
        down_ns,
    ));
    app.pointer(PointerEvent::touch(PointerPhase::Up, 0, 50.0, 50.0, up_ns));
}

// ---- O-I9: what a handler call creates ----

#[test]
fn a_handler_that_creates_per_call_leaves_live_count_flat() {
    let made: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let m = made.clone();
    let mut app = tap_app(move || {
        let s = signal(0);
        let double = memo(move || s.get() * 2);
        effect(move || {
            double.get();
        });
        m.set(Some(s));
    });
    tap(&mut app, MS, 2 * MS);
    let live = app.live_reactive_nodes();
    let first = made.get().expect("tapped");
    for i in 1..1000 {
        tap(&mut app, i * 10 * MS, i * 10 * MS + MS);
    }
    assert_eq!(app.live_reactive_nodes(), live, "flat across 1,000 taps");
    let last = made.get().expect("tapped");
    assert!(
        !app.update(|| first.is_alive()),
        "the first call's signal went"
    );
    assert!(
        app.update(|| last.is_alive()),
        "the last call's lives until the next call"
    );
}

// ---- M5: what a timer callback creates ----

#[test]
fn what_timer_callbacks_create_does_not_pile_up() {
    // Each tap sets a timer whose callback makes a signal and an effect.
    let made: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let m = made.clone();
    let mut app = tap_app(move || {
        let m = m.clone();
        after(1.0, move || {
            let s = signal(0);
            effect(move || {
                s.get();
            });
            m.set(Some(s));
        });
    });
    tap(&mut app, MS, 2 * MS);
    app.frame(10 * MS);
    let first = made.get().expect("fired");
    let live = app.live_reactive_nodes();
    for i in 1..1000 {
        let t = i * 20 * MS;
        tap(&mut app, t, t + MS);
        app.frame(t + 10 * MS);
    }
    assert_eq!(app.live_reactive_nodes(), live, "flat across 1,000 timers");
    let last = made.get().expect("fired");
    assert!(
        !app.update(|| first.is_alive()),
        "the first callback's signal went"
    );
    assert!(
        app.update(|| last.is_alive()),
        "the last callback's lives until the next timer fires"
    );
}

#[test]
fn a_timer_that_sets_itself_again_keeps_going_and_stays_flat() {
    // A blink: each run makes a signal and sets the next timer.
    fn blink(runs: Rc<Cell<u32>>) {
        after(10.0, move || {
            signal(runs.get());
            runs.set(runs.get() + 1);
            blink(runs);
        });
    }
    let runs = Rc::new(Cell::new(0));
    let r = runs.clone();
    let mut app = tap_app(move || blink(r.clone()));
    tap(&mut app, MS, 2 * MS);
    app.frame(20 * MS);
    assert_eq!(runs.get(), 1);
    let live = app.live_reactive_nodes();
    for i in 1..1000 {
        app.frame((20 + 20 * i) * MS);
    }
    assert_eq!(runs.get(), 1000, "it fires on every frame past its delay");
    assert_eq!(app.live_reactive_nodes(), live, "flat across 1,000 runs");
}

#[test]
fn a_handler_is_not_called_once_its_scope_is_gone() {
    let calls = Rc::new(Cell::new(0));
    let c = calls.clone();
    let scope = Rc::new(Cell::new(None));
    let sc = scope.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_layout(root, || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            });
            // Registered from a scope shorter-lived than the element.
            let short = create_scope(None);
            short.run(|| cx.on_tap(root, move || c.set(c.get() + 1)));
            sc.set(Some(short));
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0);
    tap(&mut app, MS, 2 * MS);
    assert_eq!(calls.get(), 1);
    let short = scope.get().expect("built");
    let live = app.live_reactive_nodes();
    app.update(|| short.dispose());
    assert!(
        app.live_reactive_nodes() < live,
        "the last call's scope went with it"
    );
    tap(&mut app, 10 * MS, 11 * MS);
    assert_eq!(calls.get(), 1, "not called once its scope is gone");
}

/// An app whose root holds a child built in a scope that the caller may dispose. The child's
/// tap handler is registered with no current scope, and makes a signal per call. Returns the
/// app and that scope; the first frame is drawn.
fn unowned_handler_app() -> (App, crate::Scope) {
    let short_slot = Rc::new(Cell::new(None));
    let slot = short_slot.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let short = create_scope(None);
            let child = short.run(|| cx.element());
            slot.set(Some(short));
            let full = || LayoutStyle {
                width: Dimension::Dp(100.0),
                height: Dimension::Dp(100.0),
                ..LayoutStyle::default()
            };
            cx.bind_layout(root, full);
            cx.bind_layout(child, full);
            cx.set_children(root, &[child]);
            // No current scope while it registers.
            super::runtime::with_runtime(|rt| {
                rt.with_context(None, None, || {
                    cx.on_tap(child, || {
                        signal(0u32);
                    })
                })
            });
            root
        }
    });
    app.set_viewport(100, 100, 1.0);
    app.frame(0);
    let short = short_slot.get().expect("built");
    (app, short)
}

#[test]
fn an_unowned_handlers_last_call_goes_with_the_handler() {
    // Control: the same app, never tapped.
    let (mut control, short) = unowned_handler_app();
    control.update(|| short.dispose());
    let expected = control.live_reactive_nodes();

    let (mut app, short) = unowned_handler_app();
    tap(&mut app, MS, 2 * MS);
    tap(&mut app, 10 * MS, 11 * MS);
    app.update(|| short.dispose());
    assert_eq!(
        app.live_reactive_nodes(),
        expected,
        "the handler went with its element, and its last call's scope with it"
    );
}

// ---- O-M24: children live with their parent ----

#[test]
fn bound_children_update_after_the_caller_scope_goes() {
    let count: Rc<Cell<Option<Signal<usize>>>> = Rc::default();
    let c = count.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let n = signal(2usize);
            c.set(Some(n));
            let caller = create_scope(None);
            caller.run(|| {
                cx.bind_children(root, move |cx| (0..n.get()).map(|_| cx.element()).collect());
            });
            caller.dispose();
            root
        }
    });
    let n = count.get().expect("built");
    assert_eq!(app.live_elements(), 3);
    app.update(|| n.set(4));
    assert_eq!(app.live_elements(), 5, "the binding lives with the parent");
}

#[test]
fn keyed_bindings_update_after_the_caller_scope_goes() {
    let keys: Rc<Cell<Option<Signal<Vec<u32>>>>> = Rc::default();
    let k = keys.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let ks = signal(vec![1, 2]);
            k.set(Some(ks));
            let caller = create_scope(None);
            caller.run(|| {
                cx.bind_keyed_children(root, move || ks.get(), |cx, _| cx.element());
            });
            caller.dispose();
            root
        }
    });
    let ks = keys.take().expect("built");
    assert_eq!(app.live_elements(), 3);
    app.update(|| ks.set(vec![1, 2, 3]));
    assert_eq!(app.live_elements(), 4, "the rows live with the parent");
    app.update(|| ks.set(vec![3]));
    assert_eq!(app.live_elements(), 2);
}

#[test]
fn children_go_with_their_parent() {
    // The other way round: a parent shorter-lived than the caller takes its children's
    // bindings with it.
    let parent_scope = Rc::new(Cell::new(None));
    let p = parent_scope.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let short = create_scope(None);
            let (dyn_list, keyed_list) = short.run(|| (cx.element(), cx.element()));
            p.set(Some(short));
            cx.set_children(root, &[dyn_list, keyed_list]);
            cx.bind_children(dyn_list, |cx| vec![cx.element()]);
            cx.bind_keyed_children(keyed_list, || vec![1u8], |cx, _| cx.element());
            root
        }
    });
    let live = app.live_reactive_nodes();
    assert_eq!(
        app.live_elements(),
        5,
        "root, two lists and a child in each"
    );
    let short = parent_scope.get().expect("built");
    app.update(|| short.dispose());
    assert_eq!(app.live_elements(), 1);
    assert!(
        app.live_reactive_nodes() < live,
        "the bindings went with the parent"
    );
}

#[test]
fn a_second_children_binding_replaces_the_first() {
    let count: Rc<Cell<Option<Signal<usize>>>> = Rc::default();
    let builds = Rc::new([Cell::new(0), Cell::new(0)]);
    let (c, b) = (count.clone(), builds.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let n = signal(2usize);
            c.set(Some(n));
            for i in 0..2 {
                let b = b.clone();
                cx.bind_children(root, move |cx| {
                    b[i].set(b[i].get() + 1);
                    (0..n.get()).map(|_| cx.element()).collect()
                });
            }
            root
        }
    });
    let n = count.get().expect("built");
    assert_eq!(app.live_elements(), 3, "only the second binding's children");
    app.update(|| n.set(3));
    assert_eq!(
        (builds[0].get(), builds[1].get()),
        (1, 2),
        "only the second rebuilds"
    );
    assert_eq!(app.live_elements(), 4);
}

#[test]
fn a_second_keyed_binding_replaces_the_first() {
    let keys: Rc<Cell<Option<Signal<Vec<u32>>>>> = Rc::default();
    let builds = Rc::new([Cell::new(0), Cell::new(0)]);
    let (k, b) = (keys.clone(), builds.clone());
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let ks = signal(vec![1, 2]);
            k.set(Some(ks));
            for i in 0..2 {
                let b = b.clone();
                cx.bind_keyed_children(
                    root,
                    move || ks.get(),
                    move |cx, _| {
                        b[i].set(b[i].get() + 1);
                        cx.element()
                    },
                );
            }
            root
        }
    });
    let ks = keys.take().expect("built");
    assert_eq!(app.live_elements(), 3, "only the second binding's rows");
    app.update(|| ks.set(vec![1, 2, 3]));
    assert_eq!(
        (builds[0].get(), builds[1].get()),
        (2, 3),
        "only the second builds the new row"
    );
    assert_eq!(app.live_elements(), 4);
}

// ---- O-M22: a runtime inside another ----

#[test]
fn a_second_app_runs_inside_a_handler_of_the_first() {
    let outer_count: Rc<Cell<Option<Signal<u32>>>> = Rc::default();
    let inner_taps = Rc::new(Cell::new(0));
    let (oc, it) = (outer_count.clone(), inner_taps.clone());
    let mut outer = tap_app(move || {
        it.set(0);
        let it2 = it.clone();
        let mut inner = tap_app(move || it2.set(it2.get() + 1));
        tap(&mut inner, MS, 2 * MS);
        inner.frame(16 * MS);
        tap(&mut inner, 20 * MS, 21 * MS);
        assert_eq!(it.get(), 2, "the inner app's handler ran");
        drop(inner);
        // The outer runtime is current again.
        if let Some(count) = oc.get() {
            count.set(count.get_untracked() + 1);
        }
    });
    let count = outer.update(|| signal(0u32));
    outer_count.set(Some(count));
    tap(&mut outer, MS, 2 * MS);
    assert_eq!(outer.update(|| count.get()), 1);
    outer.frame(16 * MS);
    tap(&mut outer, 40 * MS, 41 * MS);
    assert_eq!(outer.update(|| count.get()), 2);
}
