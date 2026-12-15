//! The swipe row's spring ends by the half-pixel rule (`settle/mod.rs`), at the density the row is
//! drawn at: a spring-back under half a pixel out ends at once and snaps exactly, a large swipe
//! still springs back fully, and a slide out counts as out within half a pixel of the edge.

use framebind_core::FlingConfig;

use super::{Fixture, MS, Step, Swipe, SwipeEdge, fixture_at};

/// The Pixel 8's density: physical pixels per dp.
const DENSITY: f32 = 2.625;
/// A 60 Hz frame, in ms.
const FRAME_MS: f32 = 16.0;

/// A 400 dp row, swipeable both ways and drawn at `scale`, dragged to `x` and let go at `v`.
fn released(x: f32, v: f32, scale: f32) -> Swipe {
    let mut s = Swipe::new(true, true);
    s.set_width(400.0);
    s.set_scale(scale);
    assert!(s.drag_start(0.0));
    s.drag_to(x);
    assert!(s.release(v, FlingConfig::default()));
    s
}

/// The content's x after each frame of [`FRAME_MS`] until the spring ends, and how it ended.
fn frames_until_stopped(s: &mut Swipe) -> (Vec<f32>, Step) {
    let mut xs = Vec::new();
    for _ in 0..1_000 {
        let step = s.step(FRAME_MS);
        xs.push(s.x);
        if step != Step::Moving {
            return (xs, step);
        }
    }
    panic!("the spring never ended");
}

/// A spring-back that starts under half a pixel out ends in its first frame, exactly at the
/// start (the old rule, 0.01 dp, ran 19 frames from here).
#[test]
fn a_spring_back_under_half_a_pixel_ends_at_once() {
    let mut s = released(-0.37 / DENSITY, 0.0, DENSITY);
    let (xs, step) = frames_until_stopped(&mut s);
    assert_eq!(xs.len(), 1, "{xs:?}");
    assert_eq!((xs[0].to_bits(), step), (0.0_f32.to_bits(), Step::Stopped));
}

/// The rule counts physical pixels: 0.3 dp is under half a pixel at density 1, 0.79 px at density
/// 2.625, where the spring goes on until it is within half a pixel.
#[test]
fn the_spring_back_rests_by_the_pixel_scale() {
    let (one, _) = frames_until_stopped(&mut released(-0.3, 0.0, 1.0));
    assert_eq!(one.len(), 1);
    let (dense, step) = frames_until_stopped(&mut released(-0.3, 0.0, DENSITY));
    assert_eq!(dense.len(), 4, "{dense:?}");
    assert_eq!((dense.last().copied(), step), (Some(0.0), Step::Stopped));
}

/// A swipe of 100 dp, let go held still, springs all the way back and never overshoots.
#[test]
fn a_large_swipe_still_springs_back_fully() {
    let mut s = released(-100.0, 0.0, DENSITY);
    let (xs, step) = frames_until_stopped(&mut s);
    assert_eq!(xs.len(), 21, "{xs:?}");
    assert_eq!((xs.last().copied(), step), (Some(0.0), Step::Stopped));
    assert!(
        xs.windows(2).all(|w| w[1] >= w[0]),
        "back towards 0: {xs:?}"
    );
    assert!(xs.iter().all(|&x| x <= 0.0), "never past it: {xs:?}");
}

/// A release with speed outward, 0.1 dp from the start, in a first call of 1 ms (the call after a
/// release gets the time since it): still a bounce that goes out, not a snap to the start.
#[test]
fn a_short_first_tick_still_bounces() {
    let mut s = released(-0.1, -150.0, DENSITY);
    assert_eq!(s.step(1.0), Step::Moving);
    let (xs, _) = frames_until_stopped(&mut s);
    let furthest = xs.iter().copied().fold(0.0_f32, f32::min);
    assert!(furthest * DENSITY < -2.0, "{furthest} dp out in {xs:?}");
}

/// A slide out is out once it is within half a physical pixel of the edge (it used to be half a
/// dp): the handler's step comes with the content shown exactly at the edge.
#[test]
fn a_slide_out_ends_at_the_edge_exactly() {
    let mut s = released(-50.0, -2_000.0, DENSITY);
    assert_eq!(
        s.motion,
        super::Motion::Committing {
            edge: SwipeEdge::Start
        }
    );
    let (xs, step) = frames_until_stopped(&mut s);
    assert_eq!(step, Step::Committed(SwipeEdge::Start));
    assert_eq!(xs.len(), 23, "{xs:?}");
    assert_eq!(xs.last().copied(), Some(-400.0), "out");
}

/// The row reads `Env::scale`: the same swipe, let go 100 dp out, draws 18 frames at 1 px per dp
/// and 21 at 2.625, since it is judged by physical pixels (the old rule drew 36 at both).
#[test]
fn the_row_gives_its_spring_the_pixel_scale() {
    let frames = |scale: f32| {
        let mut f: Fixture = fixture_at(false, scale);
        let px = |dp: f32| dp * scale;
        f.down(px(300.0), px(250.0), 0);
        f.mv(px(290.0), px(250.0), 10);
        f.mv(px(190.0), px(250.0), 20);
        f.up(px(190.0), px(250.0), 300);
        let mut ms = 300;
        let mut drawn = 0;
        while f.app.frame(ms * MS).is_some_and(|fr| fr.wants_next) && drawn < 500 {
            ms += 16;
            drawn += 1;
        }
        drawn
    };
    let (one, dense) = (frames(1.0), frames(DENSITY));
    assert_eq!((one, dense), (18, 21), "frames at 1 and at {DENSITY}");
}

/// A short first call is judged by a display frame also for a spring-back moving towards the
/// start, 0.1 dp out at 30 dp/s: it is not snapped there after 1 ms.
#[test]
fn a_short_first_tick_towards_the_start_is_not_a_snap() {
    let mut s = released(-0.1, 30.0, DENSITY);
    assert_eq!(s.step(1.0), Step::Moving);
    assert!(s.x != 0.0, "not snapped: {}", s.x);
}
