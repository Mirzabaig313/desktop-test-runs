use super::MarkedSurfaces;
use crate::alloc_count::heap_ops;
use crate::geometry::{Rect, Size};
use crate::scene::{Glass, Scene};
use crate::test_support::{glass_at, picture_at, rect};

const TOP: Rect = rect(0.0, 0.0, 400.0, 60.0);
const LOW: Rect = rect(40.0, 700.0, 320.0, 60.0);

/// The surfaces of a frame with glass at each of `surfaces`, marked to draw its fallback only where the
/// second value says so.
fn frame(surfaces: &[(Rect, bool)]) -> MarkedSurfaces {
    let mut scene = Scene::default();
    for &(bounds, fallback_only) in surfaces {
        scene.push_glass(Glass {
            fallback_only,
            ..glass_at(bounds)
        });
    }
    MarkedSurfaces::of(&scene, SURFACE)
}

const SURFACE: Size = Size { w: 400, h: 800 };

/// The surfaces of a frame with a picture at each of `pictures` and glass at each of `surfaces` over them.
fn over(pictures: &[Rect], surfaces: &[(Rect, bool)]) -> MarkedSurfaces {
    let mut scene = Scene::default();
    pictures
        .iter()
        .for_each(|&bounds| scene.push_picture(picture_at(bounds)));
    scene.new_layer();
    for &(bounds, fallback_only) in surfaces {
        scene.push_glass(Glass {
            fallback_only,
            ..glass_at(bounds)
        });
    }
    MarkedSurfaces::of(&scene, SURFACE)
}

#[test]
fn a_surface_over_a_picture_is_told_when_it_turns() {
    let bars = [(TOP, false), (LOW, false)];
    let clear = over(&[], &bars);
    let photo = rect(0.0, 300.0, 400.0, 100.0);
    assert_eq!(over(&[photo], &bars), clear, "under no reach");
    // The feed scrolls: the photo comes under the top bar, stays there while it moves, and goes.
    let under = |y: f32| over(&[rect(0.0, y, 400.0, 100.0)], &bars);
    assert!(under(80.0).turned_since(clear));
    assert!(!under(70.0).turned_since(under(80.0)), "it stays under it");
    assert!(!clear.turned_since(under(70.0)), "glass again");
    let both = over(&[TOP, LOW], &bars);
    assert!(both.turned_since(under(70.0)), "the second too");
    // Below the window's edge nothing is drawn, though the lower bar's reach passes it.
    let below = rect(40.0, 805.0, 320.0, 60.0);
    assert!(!over(&[below], &bars).turned_since(clear));
}

#[test]
fn moves_over_pictures_keep_the_targets() {
    // Buttons on the photos of a feed scroll with them, and a bar beside them changes its bounds as well.
    let at = |y: f32| {
        let photo = rect(0.0, y, 400.0, 100.0);
        let button = rect(20.0, y + 40.0, 60.0, 40.0);
        over(
            &[photo],
            &[(button, false), (rect(0.0, 700.0, 300.0 + y, 60.0), false)],
        )
    };
    assert!(!at(200.0).turned_since(at(207.0)));
}

#[test]
fn a_secret_is_told_beside_pictures() {
    let photo = [TOP];
    let before = over(&photo, &[(TOP, false), (LOW, false)]);
    let secret = over(&photo, &[(TOP, false), (LOW, true)]);
    assert!(secret.turned_since(before));
    assert!(!secret.turned_since(secret));
}

#[test]
fn a_surface_that_turns_is_told() {
    let glass = frame(&[(TOP, false), (LOW, false)]);
    let one = frame(&[(TOP, true), (LOW, false)]);
    let both = frame(&[(TOP, true), (LOW, true)]);
    assert!(one.turned_since(glass) && both.turned_since(glass));
    assert!(both.turned_since(one), "the second too");
    assert!(!one.turned_since(one), "a secret that stays");
    assert!(!glass.turned_since(both), "glass again");
    let other = frame(&[(TOP, false), (LOW, true)]);
    assert!(other.turned_since(one), "the other in its place");
    assert!(!glass.turned_since(MarkedSurfaces::default()));
}

#[test]
fn a_surface_in_anothers_place_is_told() {
    // The marked surface goes, and the one after it, glass until now, is marked and takes its place in the
    // scene's list: at its own bounds, or at the ones the first had.
    let before = frame(&[(TOP, true), (LOW, false)]);
    assert!(frame(&[(LOW, true)]).turned_since(before));
    assert!(frame(&[(TOP, true)]).turned_since(before));
    // A third surface joins, so there are as many as before.
    let third = (rect(0.0, 300.0, 200.0, 80.0), false);
    assert!(frame(&[(LOW, true), third]).turned_since(before));
}

#[test]
fn a_marked_surface_that_moves_turned_nothing() {
    // A sheet over a secret slides while a bar stays glass: no surface that showed its backdrop is marked,
    // so the bar's target stays.
    let at = |y: f32| frame(&[(LOW, false), (rect(0.0, y, 400.0, 300.0), true)]);
    assert!(!at(400.0).turned_since(at(420.0)));
}

#[test]
fn a_surface_back_over_a_secret_is_told() {
    // A sheet over a bar is glass, closes, and opens again over a secret where it was: the frame before
    // has no surface at its place, and the bar never changes, but the sheet's picture is still held.
    let open = frame(&[(LOW, false), (TOP, false)]);
    let closed = frame(&[(LOW, false)]);
    assert!(!closed.turned_since(open));
    assert!(frame(&[(LOW, false), (TOP, true)]).turned_since(closed));
}

#[test]
fn a_surface_under_its_successor_is_told() {
    // A bar fades out over a secret while the next one, glass, fades in at the same place: the glass
    // surfaces have the bounds they had.
    let before = frame(&[(TOP, false)]);
    let faded = frame(&[(TOP, true), (TOP, false)]);
    assert!(faded.turned_since(before));
    // The same while a third surface over a secret stays marked.
    let before = frame(&[(LOW, true), (TOP, false)]);
    let faded = frame(&[(LOW, true), (TOP, true), (TOP, false)]);
    assert!(faded.turned_since(before));
}

#[test]
fn stacked_surfaces_that_swap_are_told() {
    let before = frame(&[(TOP, true), (TOP, false)]);
    assert!(frame(&[(TOP, false), (TOP, true)]).turned_since(before));
}

#[test]
fn one_of_several_marked_is_told() {
    // Two are marked before and after. The second goes, and the glass one, at its own bounds, is marked
    // in its place, while a new one joins: the count and the marked places are the last frame's.
    let new = (rect(0.0, 300.0, 200.0, 80.0), false);
    let side = (rect(0.0, 100.0, 80.0, 500.0), true);
    let before = frame(&[(TOP, true), side, (LOW, false)]);
    assert!(frame(&[(TOP, true), (LOW, true), new]).turned_since(before));
    // One more turns while the page scrolls, every surface at new bounds.
    let up = |r: Rect| rect(r.x, r.y - 7.0, r.w, r.h);
    let scrolled = [(up(TOP), true), (up(side.0), true), (up(LOW), true)];
    assert!(frame(&scrolled).turned_since(before));
}

#[test]
fn telling_the_surfaces_apart_allocates_nothing() {
    let mut scene = Scene::default();
    (0..40).for_each(|_| scene.push_picture(picture_at(LOW)));
    scene.push_glass(glass_at(TOP));
    let ops = heap_ops(|| {
        let _ = MarkedSurfaces::of(&scene, SURFACE);
    });
    assert_eq!(ops, 0);
}
