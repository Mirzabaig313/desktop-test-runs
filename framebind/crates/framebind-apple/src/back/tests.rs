//! The Back swipe's one rule, alone: what each phase of a left-edge pan gives the app.

use framebind_core::{BackEdge, BackEvent, ScrollInput, ScrollInputPhase};

use super::{
    BACK_INVOKE_FRACTION, BackSwipe, MIN_BACK_RELEASE_DP_PER_S, SwipePhase, finite_in_dp,
    is_swipe_begin,
};

/// The layer's width in these tests, in px.
const WIDTH_PX: u32 = 800;
/// Physical pixels per dp in these tests.
const DENSITY: f32 = 2.0;

/// One phase on a layer of `WIDTH_PX` at `DENSITY`, with the app able to go back.
fn step(swipe: &mut BackSwipe, phase: SwipePhase, dx_px: f32, vx: f32) -> Option<BackEvent> {
    swipe.step(phase, dx_px, vx, WIDTH_PX, DENSITY, true)
}

/// A swipe that began and moved `dx_px`.
fn moved(dx_px: f32) -> BackSwipe {
    let mut swipe = BackSwipe::default();
    step(&mut swipe, SwipePhase::Begin, 0.0, 0.0);
    step(&mut swipe, SwipePhase::Move, dx_px, 0.0);
    swipe
}

#[test]
fn a_begin_starts_at_the_left_edge() {
    let mut swipe = BackSwipe::default();
    assert_eq!(
        step(&mut swipe, SwipePhase::Begin, 0.0, 0.0),
        Some(BackEvent::Started {
            edge: BackEdge::Left
        })
    );
}

#[test]
fn a_begin_without_back_starts_nothing() {
    let mut swipe = BackSwipe::default();
    let begun = swipe.step(SwipePhase::Begin, 0.0, 0.0, WIDTH_PX, DENSITY, false);
    assert_eq!(begun, None, "the app cannot go back");
    assert_eq!(
        step(&mut swipe, SwipePhase::Move, 100.0, 0.0),
        None,
        "so no swipe runs"
    );
    assert_eq!(step(&mut swipe, SwipePhase::End, 0.0, 9_000.0), None);
}

#[test]
fn past_half_the_width_goes_back() {
    let mut swipe = moved(0.0);
    let over = BACK_INVOKE_FRACTION * WIDTH_PX as f32 + 1.0;
    assert_eq!(
        step(&mut swipe, SwipePhase::Move, over, 0.0),
        Some(BackEvent::Progress {
            fraction: over / WIDTH_PX as f32
        })
    );
    assert_eq!(
        step(&mut swipe, SwipePhase::End, 0.0, 0.0),
        Some(BackEvent::Invoked)
    );
}

#[test]
fn a_fast_short_swipe_goes_back() {
    let mut swipe = moved(100.0);
    let fast = MIN_BACK_RELEASE_DP_PER_S * DENSITY;
    assert_eq!(
        step(&mut swipe, SwipePhase::End, 0.0, fast),
        Some(BackEvent::Invoked)
    );
}

#[test]
fn a_slow_short_swipe_cancels() {
    // 900 px/s is 450 dp/s at this density, under the release speed that goes back.
    let mut swipe = moved(100.0);
    const { assert!(900.0 / DENSITY < MIN_BACK_RELEASE_DP_PER_S) };
    assert_eq!(
        step(&mut swipe, SwipePhase::End, 0.0, 900.0),
        Some(BackEvent::Cancelled)
    );
}

#[test]
fn a_leftward_fling_does_not_go_back() {
    let mut swipe = moved(100.0);
    assert_eq!(
        step(&mut swipe, SwipePhase::End, 0.0, -5_000.0),
        Some(BackEvent::Cancelled)
    );
}

#[test]
fn the_fraction_is_clamped_to_one() {
    let mut swipe = moved(0.0);
    for dx_px in [10_000.0, f32::MAX] {
        assert_eq!(
            step(&mut swipe, SwipePhase::Move, dx_px, 0.0),
            Some(BackEvent::Progress { fraction: 1.0 })
        );
    }
}

#[test]
fn a_move_left_of_start_clamps_to_zero() {
    let mut swipe = moved(100.0);
    assert_eq!(
        step(&mut swipe, SwipePhase::Move, -500.0, 0.0),
        Some(BackEvent::Progress { fraction: 0.0 })
    );
}

#[test]
fn a_cancel_always_cancels() {
    let mut swipe = moved(700.0);
    assert_eq!(
        step(&mut swipe, SwipePhase::Cancel, 0.0, 9_000.0),
        Some(BackEvent::Cancelled),
        "past half, with speed, a cancel still cancels"
    );
    assert_eq!(
        step(&mut swipe, SwipePhase::End, 0.0, 9_000.0),
        None,
        "and the swipe is over"
    );
}

#[test]
fn a_cancel_without_a_swipe_is_nothing() {
    let mut swipe = BackSwipe::default();
    assert_eq!(step(&mut swipe, SwipePhase::Cancel, 0.0, 0.0), None);
}

#[test]
fn an_end_without_a_begin_is_nothing() {
    let mut swipe = BackSwipe::default();
    assert_eq!(step(&mut swipe, SwipePhase::End, 0.0, 9_000.0), None);
    assert_eq!(step(&mut swipe, SwipePhase::Move, 400.0, 0.0), None);
}

#[test]
fn a_new_begin_cancels_the_old_swipe() {
    let mut swipe = moved(300.0);
    assert_eq!(
        step(&mut swipe, SwipePhase::Begin, 0.0, 0.0),
        Some(BackEvent::Cancelled)
    );
    assert!(!swipe.is_running(), "and starts nothing by itself");
    assert_eq!(
        step(&mut swipe, SwipePhase::Begin, 0.0, 0.0),
        Some(BackEvent::Started {
            edge: BackEdge::Left
        }),
        "a begin after that starts a swipe whose sum is 0"
    );
    assert_eq!(
        step(&mut swipe, SwipePhase::Move, 80.0, 0.0),
        Some(BackEvent::Progress { fraction: 0.1 })
    );
}

#[test]
fn a_zero_width_refuses_every_phase() {
    // No layer: the fraction would be 0 / 0 or x / 0, and `NaN.clamp(0, 1)` is NaN.
    let mut idle = BackSwipe::default();
    assert_eq!(
        idle.step(SwipePhase::Begin, 0.0, 0.0, 0, DENSITY, true),
        None
    );
    assert_eq!(
        step(&mut idle, SwipePhase::Move, 100.0, 0.0),
        None,
        "the refused begin started no swipe"
    );
    let mut swipe = moved(100.0);
    for phase in [SwipePhase::Move, SwipePhase::End] {
        assert_eq!(swipe.step(phase, 0.0, 9_000.0, 0, DENSITY, true), None);
    }
    assert!(swipe.is_running(), "a refused phase changes nothing");
    assert_eq!(
        swipe.step(SwipePhase::Cancel, 0.0, 0.0, 0, DENSITY, true),
        Some(BackEvent::Cancelled),
        "a cancel is the one phase a zero width takes"
    );
}

/// A trackpad begin at the middle of the layer, in px, as the shell sends it.
fn begin_of(dx_px: f32, dy_px: f32) -> ScrollInput {
    ScrollInput::new(400.0, 800.0, dx_px, dy_px, 0, ScrollInputPhase::Begin)
}

#[test]
fn a_rightward_begin_may_start_a_swipe() {
    assert!(is_swipe_begin(&begin_of(20.0, 5.0), DENSITY));
    assert!(is_swipe_begin(&begin_of(20.0, -5.0), DENSITY));
}

#[test]
fn a_vertical_begin_never_starts_a_swipe() {
    for (dx_px, dy_px) in [
        (5.0, 20.0),
        (5.0, -20.0),
        (0.0, 20.0),
        (20.0, 20.0),
        (0.0, 0.0),
    ] {
        assert!(
            !is_swipe_begin(&begin_of(dx_px, dy_px), DENSITY),
            "({dx_px}, {dy_px}): not larger across than down"
        );
    }
}

#[test]
fn a_leftward_begin_never_starts_a_swipe() {
    // The content would move left: there is no forward to go.
    assert!(!is_swipe_begin(&begin_of(-20.0, 5.0), DENSITY));
    assert!(!is_swipe_begin(&begin_of(-20.0, 0.0), DENSITY));
}

#[test]
fn a_begin_of_another_phase_never_starts_a_swipe() {
    let end = ScrollInputPhase::End {
        velocity: [900.0, 0.0],
    };
    for phase in [ScrollInputPhase::Step, ScrollInputPhase::Update, end] {
        let input = ScrollInput::new(400.0, 800.0, 20.0, 0.0, 0, phase);
        assert!(!is_swipe_begin(&input, DENSITY), "{phase:?}");
    }
}

#[test]
fn a_begin_not_finite_in_dp_never_starts_a_swipe() {
    // Finite in px, but a density below 1 turns `f32::MAX` px into an infinite number of dp,
    // which is what the core refuses.
    assert!(!is_swipe_begin(&begin_of(f32::MAX, 0.0), 0.25));
    assert!(is_swipe_begin(&begin_of(f32::MAX, 0.0), 1.0));
    let far = ScrollInput::new(f32::MAX, 0.0, 20.0, 0.0, 0, ScrollInputPhase::Begin);
    assert!(!is_swipe_begin(&far, 0.25), "the position counts too");
    assert!(!is_swipe_begin(&begin_of(f32::NAN, 0.0), DENSITY));
    assert!(!is_swipe_begin(&begin_of(f32::INFINITY, 0.0), DENSITY));
}

#[test]
fn finite_in_dp_divides_by_the_density() {
    assert!(finite_in_dp(&[1.0, -2.0, 0.0], 2.0));
    assert!(!finite_in_dp(&[1.0, f32::MAX], 0.25));
    assert!(!finite_in_dp(&[f32::NAN], 1.0));
    assert!(!finite_in_dp(&[f32::NEG_INFINITY], 1.0));
}
