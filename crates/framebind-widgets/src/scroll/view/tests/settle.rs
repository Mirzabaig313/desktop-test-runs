//! A host fling that ends at an edge: the bounce it hands over to rests by the half-pixel rule
//! (`settle/mod.rs`), judged over the display's frame interval, at the scale the view is drawn at.

use framebind_core::{FlingSample, FlingState};

use crate::scroll::tests::{DENSITY, FRAME_MS, frames_until_rest};

use super::{MS, Motion, Scroll, rig};

/// A scroll with an 800 dp viewport over 2,000 dp, at 100 dp, drawn at [`DENSITY`], gliding
/// towards the start on a host fling at 3,000 dp/s.
fn gliding_to_the_start() -> Scroll {
    let mut s = Scroll::new(100.0);
    s.set_sizes(800.0, 2_000.0);
    s.set_scale(DENSITY);
    assert!(s.fling_with(-3_000.0, &mut |_| true));
    s
}

fn report(travelled: f32, speed: f32, ms: i64, state: FlingState) -> Option<FlingSample> {
    Some(FlingSample::new(travelled, speed, ms * MS, state))
}

/// A host fling that ends 0.37 px past the start, as a feed fling can end at the top, hands the
/// edge spring about 10 dp/s: it ends in the frame of the `Finished` report, at the edge
/// exactly. The old rule (0.01 dp) ran 22 more frames.
#[test]
fn a_fling_ending_just_past_the_edge_settles() {
    let mut s = gliding_to_the_start();
    assert!(s.advance(
        FRAME_MS,
        report(95.0, 10.0, 166, FlingState::Moving),
        &mut |_| false
    ));
    assert_eq!(s.offset, 5.0);
    let finished = report(100.0 + 0.37 / DENSITY, 10.0, 182, FlingState::Finished);
    let offsets = frames_until_rest(&mut s, finished);
    assert_eq!(offsets.len(), 1, "{offsets:?}");
    assert_eq!(offsets[0].to_bits(), 0.0_f32.to_bits(), "exactly the edge");
    assert_eq!(s.motion, Motion::Idle);
}

/// A fast fling reaching the edge a moment before its frame ends still bounces: the speed
/// counts through the frame (4 px at 100 dp/s over 16 ms), not through the 0.2 ms left after
/// the crossing, which would look slow and snap the content to the edge with no bounce. The
/// bounce peaks about 1.4 dp past the edge and returns to it exactly.
#[test]
fn a_fast_late_edge_crossing_still_bounces() {
    let mut s = gliding_to_the_start();
    assert!(s.advance(
        FRAME_MS,
        report(98.4, 100.0, 166, FlingState::Moving),
        &mut |_| false
    ));
    let moving = report(100.02, 100.0, 182, FlingState::Moving);
    let offsets = frames_until_rest(&mut s, moving);
    let furthest = offsets.iter().copied().fold(0.0_f32, f32::min);
    assert!(
        furthest < -1.0,
        "it goes past the edge: {furthest} in {offsets:?}"
    );
    assert_eq!(offsets.len(), 12, "{offsets:?}");
    assert_eq!(offsets.last().copied(), Some(0.0), "exactly the edge");
    assert_eq!(s.motion, Motion::Idle);
}

/// A glide that crosses the start in a first call of 1 ms, as the call after a release can be,
/// hands the spring its speed and bounces: the spring is judged by a display frame.
#[test]
fn a_short_first_tick_at_an_edge_still_bounces() {
    let mut s = gliding_to_the_start();
    let crossing = report(100.05, 150.0, 101, FlingState::Moving);
    assert!(s.advance(1.0, crossing, &mut |_| false), "still moving");
    let offsets = frames_until_rest(&mut s, None);
    let furthest = offsets.iter().copied().fold(0.0_f32, f32::min);
    assert!(
        furthest * DENSITY < -2.0,
        "{furthest} dp out in {offsets:?}"
    );
    assert_eq!(offsets.last().copied(), Some(0.0), "exactly the edge");
}

/// The view tells the physics the scale it is drawn at. A fling that hands over 20 dp/s is
/// 0.3 px a frame at density 1, so it would end at once; at density 2.625 it is 0.84 px a
/// frame and the content bounces.
#[test]
fn the_view_gives_the_bounce_its_pixel_scale() {
    let mut r = rig(200, false);
    r.app.set_viewport(1_050, 2_100, DENSITY);
    r.host_flings();
    r.set_offset(1_500.0);
    r.frame(16);
    r.flick(200.0, -30.0, 100);
    let (id, speed, _) = r.host.only_start();
    assert!(speed > 1_000.0, "released at {speed} dp/s");
    let released = r.offset();
    let at = |r: &mut super::Rig, travelled: f32, speed: f32, state: FlingState, ms: i64| {
        r.app.report_fling(id, travelled, speed, state, ms * MS);
        r.frame_without_reports(ms)
    };
    assert!(at(&mut r, released - 5.0, 20.0, FlingState::Moving, 166));
    let finished = at(&mut r, released + 0.01, 20.0, FlingState::Finished, 182);
    assert!(finished, "the bounce goes on past the Finished report");
    let offsets = r.run(16);
    let furthest = offsets.iter().copied().fold(0.0_f32, f32::min);
    assert!(
        furthest < -0.2,
        "it goes past the start: {furthest} in {offsets:?}"
    );
    assert_eq!(offsets.last().copied(), Some(0.0), "exactly the edge");
    r.assert_at_rest();
}

/// A drag 100 dp past the start, held, then let go springs all the way back to the edge and
/// asks for no frame after it.
#[test]
fn a_released_overscroll_returns_to_the_edge_exactly() {
    use framebind_core::PointerPhase;
    let mut r = rig(200, false);
    r.app.set_viewport(1_050, 2_100, DENSITY);
    r.frame(16);
    // The rig's touches are in pixels.
    r.touch(PointerPhase::Down, 300.0, 100);
    r.touch(PointerPhase::Move, 330.0, 110);
    r.touch(PointerPhase::Move, 1_030.0, 150);
    let out = r.offset();
    assert!(out < -50.0, "pulled past the start: {out}");
    r.touch(PointerPhase::Up, 1_030.0, 500);
    let offsets = r.run(16);
    assert_eq!(offsets.len(), 20, "{offsets:?}");
    assert_eq!(offsets.last().copied(), Some(0.0), "exactly the edge");
    r.assert_at_rest();
}
