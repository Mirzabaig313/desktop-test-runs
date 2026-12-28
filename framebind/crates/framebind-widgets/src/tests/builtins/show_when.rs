//! `show_when`: a child that exists only while a condition holds, and takes no room otherwise.

use std::cell::Cell;
use std::rc::Rc;

use framebind_core::{BuildCx, Signal, View, on_cleanup, signal};
use framebind_test::{Finder, TestApp};

use crate::tests::{Slot, probe};
use crate::{button, column, show_when, text};

#[derive(Default)]
struct Counts {
    made: Cell<u32>,
    disposed: Cell<u32>,
}

fn counted_child(counts: Rc<Counts>) -> impl View + 'static {
    move |cx: &mut BuildCx| {
        counts.made.set(counts.made.get() + 1);
        let disposed = Rc::clone(&counts);
        on_cleanup(move || disposed.disposed.set(disposed.disposed.get() + 1));
        button("Child").build(cx)
    }
}

fn app_over_level() -> (TestApp, Signal<u32>, Rc<Counts>) {
    let counts = Rc::new(Counts::default());
    let made = Rc::new(Cell::new(None));
    let (c, slot) = (Rc::clone(&counts), made.clone());
    let app = TestApp::new(move || {
        let level = signal(1_u32);
        slot.set(Some(level));
        let counts = Rc::clone(&c);
        column((
            text("Before"),
            show_when(
                move || level.get() > 0,
                move || counted_child(Rc::clone(&counts)),
            ),
        ))
    });
    (app, made.get().expect("built"), counts)
}

#[test]
fn the_child_shows_while_the_condition_holds() {
    let (mut app, level, _) = app_over_level();
    let child = Finder::label("Child");
    assert!(app.shows(&child), "shown at the start");
    app.update(|| level.set(0));
    app.frame();
    assert!(!app.shows(&child), "gone when the condition fails");
    app.update(|| level.set(5));
    app.frame();
    assert!(app.shows(&child), "back when it holds again");
}

#[test]
fn hiding_disposes_the_childs_scope() {
    let (mut app, level, counts) = app_over_level();
    assert_eq!((counts.made.get(), counts.disposed.get()), (1, 0));
    app.update(|| level.set(0));
    app.frame();
    assert_eq!(counts.disposed.get(), 1, "the child's scope went with it");
    app.update(|| level.set(1));
    app.frame();
    assert_eq!(counts.made.get(), 2, "showing builds a new child");
    assert_eq!(counts.disposed.get(), 1, "and disposes nothing");
}

#[test]
fn an_unchanged_answer_rebuilds_nothing() {
    let (mut app, level, counts) = app_over_level();
    let nodes = app.counts().live_reactive_nodes;
    for n in [2, 3, 7] {
        app.update(|| level.set(n));
        app.frame();
    }
    assert_eq!(counts.made.get(), 1, "the answer stayed true");
    assert_eq!(counts.disposed.get(), 0, "nothing was disposed");
    assert_eq!(app.counts().live_reactive_nodes, nodes, "nothing was made");
    app.update(|| level.set(0));
    app.frame();
    for n in [0, 0] {
        app.update(|| level.set(n));
        app.frame();
    }
    assert_eq!(counts.disposed.get(), 1, "hidden once, however often set");
}

fn gapped(cond: bool) -> TestApp {
    TestApp::new(move || {
        column((
            button("A"),
            show_when(move || cond, || button("B")),
            button("C"),
        ))
        .gap(10.0)
    })
}

#[test]
fn a_hidden_child_takes_no_gap() {
    let (mut hidden, mut shown) = (gapped(false), gapped(true));
    let edge = |app: &mut TestApp| {
        let (a, c) = (app.node(&Finder::label("A")), app.node(&Finder::label("C")));
        (a.bounds_dp, c.bounds_dp)
    };
    let (a, c) = edge(&mut hidden);
    assert_eq!(c.y0 - a.y1, 10.0, "one gap, as if the slot were not there");
    let (a, c) = edge(&mut shown);
    let b = shown.node(&Finder::label("B")).bounds_dp;
    assert_eq!(b.y0 - a.y1, 10.0, "a gap above the child");
    assert_eq!(c.y0 - b.y1, 10.0, "and one below");
}

#[test]
fn a_childs_grow_stops_at_the_wrapper() {
    let grown = Slot::default();
    let slot = grown.clone();
    let app = TestApp::new(move || {
        column((show_when(
            || true,
            move || probe(column((text("Grow"),)).grow(1.0), &slot),
        ),))
        .grow(1.0)
    });
    let frame = app
        .app()
        .layout_of(grown.get().expect("built"))
        .expect("alive");
    assert!(
        frame.h < 100.0,
        "as tall as its text, not the screen: {}",
        frame.h
    );
}

#[test]
fn show_when_at_rest_allocates_nothing() {
    for cond in [true, false] {
        let mut app = gapped(cond);
        app.assert_steady();
    }
}

fn nodes_when(app: &mut TestApp, on: Signal<bool>, shown: bool) -> usize {
    app.update(|| on.set(shown));
    app.frame();
    app.counts().live_reactive_nodes
}

fn app_with_hidden_button<V: View + 'static>(
    first: impl Fn() -> V + 'static,
) -> (TestApp, Signal<bool>) {
    let made = Rc::new(Cell::new(None));
    let slot = made.clone();
    let app = TestApp::new(move || {
        let on = signal(false);
        slot.set(Some(on));
        column((first(), show_when(move || on.get(), || button("Child"))))
    });
    (app, made.get().expect("built"))
}

#[test]
fn only_the_first_themed_show_adds_a_node() {
    // The hidden button's first build computes the app's theme memo, which stays as long as the
    // app: one node more after the first show and hide.
    let (mut app, on) = app_with_hidden_button(|| move |cx: &mut BuildCx| cx.element());
    let start = app.counts().live_reactive_nodes;
    assert!(
        nodes_when(&mut app, on, true) > start,
        "the button is shown"
    );
    let after_show = nodes_when(&mut app, on, false);
    assert_eq!(after_show, start + 1, "the theme memo's run scope");
    for round in 0..10 {
        nodes_when(&mut app, on, true);
        assert_eq!(nodes_when(&mut app, on, false), after_show, "round {round}");
    }
    // The text reads the theme while the root builds, so no show leaves a node.
    let (mut app, on) = app_with_hidden_button(|| text("Before"));
    let start = app.counts().live_reactive_nodes;
    for round in 0..10 {
        nodes_when(&mut app, on, true);
        assert_eq!(nodes_when(&mut app, on, false), start, "round {round}");
    }
}
