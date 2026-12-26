//! Elements drawn on top, clipped by their nearest clipping scroller.

use crate::testing;
use std::rc::Rc;

use super::{CARD, EDGE, Log, entries, filled, note, painter, placed, tap_at};
use crate::{App, BuildCx, Transform, Visual};

#[test]
fn on_top_is_clipped_by_nearest_scroller() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            // A scroller: clipping and scrollable, 100..300 dp down.
            let viewport = cx.element();
            cx.bind_layout(viewport, || placed(0.0, 100.0, 400.0, 200.0));
            cx.bind_visual(viewport, || Visual {
                clip: true,
                ..Visual::default()
            });
            cx.set_scrollable(viewport, true);
            // A clipping box inside it that is no scroller: on-top elements ignore its clip.
            let row = cx.element();
            cx.bind_layout(row, || placed(0.0, 0.0, 400.0, 50.0));
            cx.bind_visual(row, || Visual {
                clip: true,
                ..Visual::default()
            });
            // Half past the scroller's bottom edge (260..360 dp), and one wholly below it
            // (500..550 dp).
            let half = cx.element();
            cx.bind_layout(half, || placed(0.0, 160.0, 100.0, 100.0));
            cx.bind_visual(half, || filled(CARD));
            cx.set_on_top(half, true);
            let ll = l.clone();
            cx.on_tap(half, move || note(&ll, "half"));
            let below = cx.element();
            cx.bind_layout(below, || placed(200.0, 400.0, 100.0, 50.0));
            cx.bind_visual(below, || filled(EDGE));
            cx.set_on_top(below, true);
            let ll = l.clone();
            cx.on_tap(below, move || note(&ll, "below"));
            cx.set_children(row, &[half, below]);
            cx.set_children(viewport, &[row]);
            cx.set_children(root, &[viewport]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let i = testing::instances(&app.frame(0).expect("frame").scene);
    assert_eq!(
        i.quads.len(),
        1,
        "the one wholly outside is culled: {:?}",
        i.quads
    );
    assert_eq!(i.quads[0].bounds, [0.0, 260.0, 100.0, 100.0]);
    assert_eq!(
        i.quads[0].clip,
        [0.0, 100.0, 400.0, 200.0],
        "cut at the scroller's edge, not the row's"
    );
    // Hit only where it shows.
    tap_at(&mut app, 50.0, 330.0);
    tap_at(&mut app, 250.0, 520.0);
    assert_eq!(entries(&log), Vec::<String>::new(), "nothing past the edge");
    tap_at(&mut app, 50.0, 280.0);
    assert_eq!(entries(&log), ["half"]);
}

/// A cover of the 400 x 800 dp window, built in a small clipping scroller of a page that is moved
/// and scaled, starts at the window's corner at its laid-out size and is hit there.
#[test]
fn a_window_cover_leaves_its_parents_place() {
    let log: Log = Rc::default();
    let l = log.clone();
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let page = cx.element();
            cx.bind_layout(page, || placed(40.0, 60.0, 320.0, 680.0));
            cx.bind_transform(page, || Transform::scale(0.5).then_translate(30.0, 0.0));
            let viewport = cx.element();
            cx.bind_layout(viewport, || placed(10.0, 100.0, 200.0, 200.0));
            cx.bind_visual(viewport, || Visual::default().clip(true));
            cx.set_scrollable(viewport, true);
            let cover = cx.element();
            cx.bind_layout(cover, || placed(5.0, 7.0, 400.0, 800.0));
            cx.bind_visual(cover, || filled(CARD));
            cx.set_covers_window(cover, true);
            let ll = l.clone();
            cx.on_tap_at(cover, move |x, y| note(&ll, &format!("cover {x} {y}")));
            let inside = cx.element();
            cx.bind_layout(inside, || placed(300.0, 700.0, 50.0, 50.0));
            cx.bind_visual(inside, || filled(EDGE));
            cx.set_children(cover, &[inside]);
            cx.set_children(viewport, &[cover]);
            cx.set_children(page, &[viewport]);
            cx.set_children(root, &[page]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let i = testing::instances(&app.frame(0).expect("frame").scene);
    let drawn: Vec<_> = i.quads.iter().map(|q| q.bounds).collect();
    assert_eq!(
        drawn,
        [[0.0, 0.0, 400.0, 800.0], [300.0, 700.0, 50.0, 50.0]]
    );
    tap_at(&mut app, 2.0, 790.0);
    assert_eq!(entries(&log), ["cover 2 790"]);
}

/// An element that is no longer on top is no cover either: on top again, it is drawn in its place.
#[test]
fn on_top_false_ends_a_window_cover() {
    let mut app = App::new(painter(), move || {
        move |cx: &mut BuildCx| {
            let root = cx.element();
            let cover = cx.element();
            cx.bind_layout(cover, || placed(5.0, 7.0, 400.0, 800.0));
            cx.bind_visual(cover, || filled(CARD));
            cx.set_covers_window(cover, true);
            cx.set_on_top(cover, false);
            cx.set_on_top(cover, true);
            cx.set_children(root, &[cover]);
            root
        }
    });
    app.set_viewport(400, 800, 1.0);
    let i = testing::instances(&app.frame(0).expect("frame").scene);
    let drawn: Vec<_> = i.quads.iter().map(|q| q.bounds).collect();
    assert_eq!(drawn, [[5.0, 7.0, 400.0, 800.0]]);
}
