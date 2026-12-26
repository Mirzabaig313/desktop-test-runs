//! The table of content insets ([`BuildCx::bind_content_inset`]) holds the live scrollers with an
//! inset, and nothing for any other element.

use crate::{App, BuildCx, ElementId, Signal, signal};

use super::{painter, slot, take};

/// What a test writes: whether the second scroller is built, and its insets.
#[derive(Clone, Copy)]
struct Knobs {
    shown: Signal<bool>,
    inset: Signal<(f32, f32)>,
}

/// A scroller whose insets follow `inset`.
fn scroller(cx: &mut BuildCx, inset: Signal<(f32, f32)>) -> ElementId {
    let e = cx.element();
    cx.on_scroll_page(e, |_| true);
    cx.bind_content_inset(e, move || inset.get());
    e
}

/// A root with one scroller that stays, under a bar of 10 dp, and one built while `shown`.
fn app() -> (App, Knobs) {
    let made = slot::<Knobs>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let knobs = Knobs {
            shown: signal(true),
            inset: signal((10.0, 20.0)),
        };
        m.set(Some(knobs));
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let stays = signal((10.0, 0.0));
            cx.bind_children(root, move |cx| {
                let mut children = vec![scroller(cx, stays)];
                if knobs.shown.get() {
                    children.push(scroller(cx, knobs.inset));
                }
                children
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    (app, take(&made))
}

#[test]
fn a_removed_scroller_leaves_no_inset() {
    let (mut app, k) = app();
    assert_eq!(app.content_inset_count(), 2);
    for round in 0..10 {
        app.update(|| k.shown.set(false));
        assert_eq!(app.content_inset_count(), 1, "removed, round {round}");
        app.update(|| k.shown.set(true));
        assert_eq!(app.content_inset_count(), 2, "built again, round {round}");
    }
}

#[test]
fn an_inset_of_zero_is_not_kept() {
    let (mut app, k) = app();
    for none in [(0.0, 0.0), (f32::NAN, -5.0)] {
        app.update(|| k.inset.set(none));
        assert_eq!(app.content_inset_count(), 1, "{none:?}");
        app.update(|| k.inset.set((0.0, 20.0)));
        assert_eq!(app.content_inset_count(), 2);
    }
}

/// A binding made for a scroller that is gone already keeps no entry: nothing would remove it.
#[test]
fn a_gone_scroller_gets_no_inset() {
    let made = slot::<Signal<u32>>();
    let m = made.clone();
    let mut app = App::new(painter(), move || {
        let build = signal(0_u32);
        m.set(Some(build));
        let inset = signal((10.0, 20.0));
        let last = slot::<ElementId>();
        move |cx: &mut BuildCx| {
            let root = cx.element();
            cx.bind_children(root, move |cx| {
                build.get();
                if let Some(gone) = last.take() {
                    cx.bind_content_inset(gone, || (5.0, 5.0));
                }
                let e = scroller(cx, inset);
                last.set(Some(e));
                vec![e]
            });
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    app.frame(0).expect("first frame");
    let build = take(&made);
    for i in 1..=3 {
        app.update(|| build.set(i));
        assert_eq!(app.content_inset_count(), 1, "build {i}");
    }
}
