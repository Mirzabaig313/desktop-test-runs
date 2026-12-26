//! The island's geometry, gap rule and state on plain values: no element, no `App`, no frame.

use framebind_core::{Edges, LayoutFrame, SpringConfig};

use super::{
    CONTENT_GAP_DP, CONTENT_IN_MS, CONTENT_OUT_MS, CORNER_INSET, Geometry, ISLAND_DAMPING_RATIO,
    ISLAND_SPRING, ISLAND_STIFFNESS, MAX_OVERSHOOT_DP, Morph, PILL_GAP_DP, PILL_HEIGHT_DP,
    PILL_WIDTH_DP, SHAPE_FADE_PROGRESS, Shape, content_fits, fade_in_fraction, fade_in_level,
    fade_out_fraction, fade_out_level, gap_dp, scrim_alpha, shape_alpha,
};
use crate::settle::spring_toward;
use crate::tests::{close_to, first_reach_step};
use crate::theme::{RADIUS, SPACE};

/// The Poco's density, in px per dp.
const POCO_PX_PER_DP: f32 = 3.25;
/// The Poco's window width, in dp.
const WINDOW_WIDTH_DP: f32 = 390.0;
/// The longest an enter or an exit runs in these tests, in steps.
const MAX_STEPS: usize = 1_000;
/// The longest a spring that `SpringConfig` clamps to its slowest takes to settle, at 120 Hz:
/// its doc gives about 45 s for a spring 100 away.
const MAX_SLOW_STEPS: usize = 5_400;
/// A step short enough that the progress moves under 0.01 in it, in ms.
const FINE_STEP_MS: u32 = 1;

fn poco_safe_area() -> Edges {
    Edges {
        top: 32.0,
        bottom: 24.0,
        ..Edges::default()
    }
}

/// The example card of the design: 358 dp wide, 200 dp tall, its bottom edge 440 dp below the
/// pill's (the pill's bottom is at 32 + 8 + 36 = 76 dp).
fn example_card() -> LayoutFrame {
    LayoutFrame {
        x: 16.0,
        y: 316.0,
        w: 358.0,
        h: 200.0,
    }
}

fn geometry_for(card: LayoutFrame) -> Geometry {
    Geometry::new(WINDOW_WIDTH_DP, poco_safe_area(), card, POCO_PX_PER_DP)
}

fn example() -> Geometry {
    geometry_for(example_card())
}

fn frame_ms(hz: f32) -> f32 {
    1_000.0 / hz
}

fn right(r: LayoutFrame) -> f32 {
    r.x + r.w
}

fn bottom(r: LayoutFrame) -> f32 {
    r.y + r.h
}

/// An island that is open and at rest.
fn settled(geometry: &Geometry, dt_ms: f32) -> Morph {
    let mut morph = Morph::new();
    morph.open(false);
    run(&mut morph, geometry, dt_ms);
    assert!(morph.is_settled(), "the enter ended");
    morph
}

/// Steps until the motion ends; returns the number of steps.
fn run(morph: &mut Morph, geometry: &Geometry, dt_ms: f32) -> usize {
    run_within(morph, geometry, dt_ms, MAX_STEPS)
}

/// [`run`] with a bound of `limit` steps.
fn run_within(morph: &mut Morph, geometry: &Geometry, dt_ms: f32, limit: usize) -> usize {
    for steps in 1..=limit {
        if !morph.step(dt_ms, geometry) {
            return steps;
        }
    }
    panic!("the motion did not end in {limit} steps");
}

/// The step of an enter at which the content's latch sets, and the progress then.
fn latch_step(geometry: &Geometry, dt_ms: f32) -> (usize, f32) {
    let mut morph = Morph::new();
    morph.open(false);
    for steps in 1..=MAX_STEPS {
        morph.step(dt_ms, geometry);
        if morph.actions_enabled() {
            return (steps, morph.progress());
        }
    }
    panic!("the latch did not set");
}

/// Whether `(x, y)` lies inside `shape`'s rounded rectangle, within `tolerance` dp.
fn inside_rounded(shape: Shape, x: f32, y: f32, tolerance: f32) -> bool {
    let r = shape.radius_dp;
    let rect = shape.rect;
    if x < rect.x - tolerance || x > right(rect) + tolerance {
        return false;
    }
    if y < rect.y - tolerance || y > bottom(rect) + tolerance {
        return false;
    }
    let cx = x.clamp(rect.x + r, right(rect) - r);
    let cy = y.clamp(rect.y + r, bottom(rect) - r);
    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() <= r + tolerance
}

/// The four corner points of the content: `CONTENT_GAP_DP` in from two edges of the card.
fn content_corners(card: LayoutFrame) -> [(f32, f32); 4] {
    let (l, t) = (card.x + CONTENT_GAP_DP, card.y + CONTENT_GAP_DP);
    let (r, b) = (right(card) - CONTENT_GAP_DP, bottom(card) - CONTENT_GAP_DP);
    [(l, t), (r, t), (l, b), (r, b)]
}

// The constants.

#[test]
fn constants_hold_the_designed_values() {
    assert_eq!((ISLAND_STIFFNESS, ISLAND_DAMPING_RATIO), (60.0, 0.7));
    assert_eq!(ISLAND_SPRING, SpringConfig::new(60.0, 0.7));
    assert_eq!(Morph::new(), Morph::with_spring(ISLAND_SPRING));
    assert_eq!((CONTENT_IN_MS, CONTENT_OUT_MS), (200, 150));
    assert_eq!(CONTENT_GAP_DP, SPACE.xl);
    assert!(close_to(CORNER_INSET, 0.292_893, 1e-6));
    assert_eq!(
        (PILL_WIDTH_DP, PILL_HEIGHT_DP, PILL_GAP_DP),
        (120.0, 36.0, 8.0)
    );
    assert_eq!(MAX_OVERSHOOT_DP, SPACE.xl / 2.0);
    assert_eq!(SHAPE_FADE_PROGRESS, 0.35);
}

// The geometry.

#[test]
fn at_zero_the_shape_is_the_pill() {
    let safe_area = Edges {
        top: 32.0,
        start: 10.0,
        end: 30.0,
        bottom: 24.0,
    };
    let geometry = Geometry::new(WINDOW_WIDTH_DP, safe_area, example_card(), POCO_PX_PER_DP);
    let shape = geometry.shape(0.0);
    // The safe area's horizontal centre is (10 + 390 - 30) / 2 = 185 dp.
    assert!(close_to(shape.rect.x + shape.rect.w / 2.0, 185.0, 1e-4));
    assert_eq!(shape.rect.y, 32.0 + PILL_GAP_DP);
    assert_eq!(
        (shape.rect.w, shape.rect.h),
        (PILL_WIDTH_DP, PILL_HEIGHT_DP)
    );
    assert_eq!(shape.radius_dp, PILL_HEIGHT_DP / 2.0);
    assert_eq!(
        geometry.shape(-0.3),
        shape,
        "below 0 the shape stays the pill"
    );
}

#[test]
fn at_one_the_shape_is_the_card() {
    let shape = example().shape(1.0);
    assert_eq!(shape.rect, example_card());
    assert_eq!(shape.radius_dp, RADIUS.l);
}

#[test]
fn at_one_half_each_edge_is_half_way() {
    let geometry = example();
    let (pill, card, half) = (
        geometry.shape(0.0).rect,
        example_card(),
        geometry.shape(0.5),
    );
    let mid = |a: f32, b: f32| (a + b) / 2.0;
    assert!(close_to(half.rect.x, mid(pill.x, card.x), 1e-4));
    assert!(close_to(half.rect.y, mid(pill.y, card.y), 1e-4));
    assert!(close_to(
        right(half.rect),
        mid(right(pill), right(card)),
        1e-4
    ));
    assert!(close_to(
        bottom(half.rect),
        mid(bottom(pill), bottom(card)),
        1e-4
    ));
    assert!(close_to(
        half.radius_dp,
        mid(PILL_HEIGHT_DP / 2.0, RADIUS.l),
        1e-4
    ));
}

#[test]
fn the_pill_is_never_wider_than_the_card() {
    let card = LayoutFrame {
        w: 80.0,
        ..example_card()
    };
    let pill = geometry_for(card).shape(0.0);
    assert_eq!(pill.rect.w, 80.0);
    assert!(close_to(pill.rect.x + 40.0, WINDOW_WIDTH_DP / 2.0, 1e-4));
}

#[test]
fn the_radius_never_passes_half_the_smaller_side() {
    let card = LayoutFrame {
        w: 20.0,
        h: 24.0,
        ..example_card()
    };
    let geometry = geometry_for(card);
    for i in 0..=120 {
        let shape = geometry.shape(i as f32 / 100.0);
        let half_side = shape.rect.w.min(shape.rect.h) / 2.0;
        assert!(shape.radius_dp <= half_side + 1e-5, "p = {i}%");
        assert!(shape.radius_dp >= 0.0);
    }
    assert_eq!(geometry.shape(0.0).radius_dp, 10.0);
    assert_eq!(geometry.shape(1.0).radius_dp, 10.0);
}

#[test]
fn past_one_each_edge_overshoots_along_tanh() {
    let geometry = example();
    let (pill, card) = (geometry.shape(0.0).rect, example_card());
    let soft = |raw: f32| MAX_OVERSHOOT_DP * (raw / MAX_OVERSHOOT_DP).tanh();
    for p in [1.01_f32, 1.03, 1.046, 1.05] {
        let shape = geometry.shape(p).rect;
        let past = p - 1.0;
        let edges = [
            (shape.x, card.x, card.x - pill.x),
            (shape.y, card.y, card.y - pill.y),
            (right(shape), right(card), right(card) - right(pill)),
            (bottom(shape), bottom(card), bottom(card) - bottom(pill)),
        ];
        for (edge, rest, travel) in edges {
            assert!(close_to(edge, rest + soft(past * travel), 1e-3), "p = {p}");
            assert!((edge - rest).abs() < MAX_OVERSHOOT_DP, "p = {p}");
        }
        assert!(shape.y > card.y, "the top edge moves down into the card");
        assert!(
            bottom(shape) > bottom(card),
            "the bottom edge goes below it"
        );
        assert!(
            shape.x < card.x && right(shape) > right(card),
            "the sides go out"
        );
    }
    // Far past any overshoot of the spring, `f32` rounds `tanh` to 1: the cap holds exactly.
    let far = geometry.shape(2.0).rect;
    assert!(bottom(far) - bottom(card) <= MAX_OVERSHOOT_DP);
    assert!(far.y - card.y <= MAX_OVERSHOOT_DP);
}

#[test]
fn the_shape_and_scrim_alphas_follow_progress() {
    assert_eq!(shape_alpha(-0.2), 0.0);
    assert_eq!(shape_alpha(0.0), 0.0);
    assert!(close_to(shape_alpha(SHAPE_FADE_PROGRESS / 2.0), 0.5, 1e-6));
    assert_eq!(shape_alpha(SHAPE_FADE_PROGRESS), 1.0);
    assert_eq!(shape_alpha(1.04), 1.0);
    // The fade takes a third of the travel: a tenth of the way in, the shape is still faint.
    assert!(close_to(shape_alpha(0.175), 0.5, 1e-6));
    assert!(close_to(shape_alpha(0.1), 0.1 / 0.35, 1e-6));
    assert!(shape_alpha(0.34) < 1.0);
    assert_eq!(scrim_alpha(-0.2), 0.0);
    assert_eq!(scrim_alpha(0.25), 0.25);
    assert_eq!(scrim_alpha(1.04), 1.0);
}

// The gap rule.

#[test]
fn the_threshold_takes_the_corner_off_the_gap() {
    let r = RADIUS.l;
    let threshold = CONTENT_GAP_DP - CORNER_INSET * r;
    assert!(close_to(threshold, 19.313_7, 1e-3));
    assert!(content_fits(threshold, r));
    assert!(!content_fits(threshold + 0.01, r));
    // The threshold follows the radius of the frame.
    assert!(content_fits(18.7, 18.0));
    assert!(!content_fits(18.7, 20.0));
}

#[test]
fn a_19_3_dp_bottom_gap_starts_content() {
    let card = example_card();
    let shape_short_by = |gap: f32| LayoutFrame {
        h: card.h - gap,
        ..card
    };
    assert!(close_to(gap_dp(shape_short_by(19.4), card), 19.4, 1e-4));
    assert!(!content_fits(gap_dp(shape_short_by(19.4), card), RADIUS.l));
    assert!(content_fits(gap_dp(shape_short_by(19.3), card), RADIUS.l));
}

#[test]
fn the_gap_is_the_largest_inner_edge() {
    let card = example_card();
    let shape = LayoutFrame {
        x: card.x + 3.0,
        y: card.y - 5.0,
        w: card.w - 3.0 - 7.0,
        h: card.h + 5.0 + 2.0,
    };
    assert!(close_to(gap_dp(shape, card), 7.0, 1e-4));
    let around = LayoutFrame {
        x: card.x - 1.0,
        y: card.y - 1.0,
        w: card.w + 2.0,
        h: card.h + 2.0,
    };
    assert_eq!(gap_dp(around, card), 0.0);
}

#[test]
fn a_content_corner_sits_inside_the_rounded_corner() {
    let card = example_card();
    let r = RADIUS.l;
    // A shape short of the card by `gap` on its left and bottom edges at once: the case in
    // which a rounded corner cuts towards a content corner.
    let shape_with = |gap: f32| Shape {
        rect: LayoutFrame {
            x: card.x + gap,
            y: card.y,
            w: card.w - gap,
            h: card.h - gap,
        },
        radius_dp: r,
    };
    let corner = (card.x + CONTENT_GAP_DP, bottom(card) - CONTENT_GAP_DP);
    let threshold = CONTENT_GAP_DP - CORNER_INSET * r;
    assert!(inside_rounded(
        shape_with(threshold),
        corner.0,
        corner.1,
        1e-3
    ));
    // A threshold without the corner term starts the content with the corner outside.
    let no_corner_term = CONTENT_GAP_DP - 0.01;
    assert!(!inside_rounded(
        shape_with(no_corner_term),
        corner.0,
        corner.1,
        1e-3
    ));
    assert!(!content_fits(no_corner_term, r));
}

#[test]
fn on_the_latch_step_the_content_is_inside() {
    for hz in [120.0, 60.0] {
        let geometry = example();
        let (_, p) = latch_step(&geometry, frame_ms(hz));
        let shape = geometry.shape(p);
        for (x, y) in content_corners(example_card()) {
            assert!(inside_rounded(shape, x, y, 1e-3), "{hz} Hz, p = {p}");
        }
    }
}

#[test]
fn a_short_card_shows_before_a_tall_one() {
    let card = |h: f32| LayoutFrame {
        x: 16.0,
        y: 428.0 - h / 2.0,
        w: 358.0,
        h,
    };
    // Steps of 1 ms, so the size of a frame does not hide the order.
    let short = latch_step(&geometry_for(card(120.0)), FINE_STEP_MS as f32);
    let tall = latch_step(&geometry_for(card(400.0)), FINE_STEP_MS as f32);
    assert!(short.0 < tall.0, "short {short:?}, tall {tall:?}");
}

#[test]
fn a_window_tall_card_shows_at_the_end() {
    // From 16 dp under the safe area's top to 16 dp over its bottom.
    let card = LayoutFrame {
        x: 16.0,
        y: 48.0,
        w: 358.0,
        h: 760.0,
    };
    let (_, p) = latch_step(&geometry_for(card), FINE_STEP_MS as f32);
    let (_, example_p) = latch_step(&example(), FINE_STEP_MS as f32);
    assert!(p >= 0.97, "p = {p}");
    assert!(p > example_p);
}

#[test]
fn a_started_content_keeps_its_latch() {
    // Fine steps, so the step after the latch still leaves `p` under 1.
    let dt = FINE_STEP_MS as f32;
    let mut morph = Morph::new();
    morph.open(false);
    let geometry = example();
    while !morph.actions_enabled() {
        morph.step(dt, &geometry);
    }
    // The card grows (a larger font), so the shape no longer covers its content.
    let grown = geometry_for(LayoutFrame {
        y: 100.0,
        h: 1_000.0,
        ..example_card()
    });
    morph.step(dt, &grown);
    assert!(morph.progress() < 1.0);
    assert!(!grown.covers_content(morph.progress()));
    assert!(morph.actions_enabled());
    assert!(morph.content_level() > 0.0, "the content keeps fading in");
}

// Phases and timing.

/// Runs an enter of the example on `spring` at `hz` and returns the step at which `p` first reaches 1, the
/// highest `p`, and the step at which the enter ends.
fn enter_steps(spring: SpringConfig, hz: u32) -> (u32, f32, u32) {
    let dt = frame_ms(hz as f32);
    let geometry = example();
    let mut morph = Morph::with_spring(spring);
    morph.open(false);
    let (mut first_one, mut peak) = (None, 0.0_f32);
    for steps in 1..=MAX_STEPS as u32 {
        let running = morph.step(dt, &geometry);
        if morph.progress() >= 1.0 && first_one.is_none() {
            first_one = Some(steps);
        }
        peak = peak.max(morph.progress());
        if !running {
            assert_eq!(morph.progress(), 1.0, "the enter ends at 1 exactly");
            assert!(morph.is_settled() && morph.content_level() == 1.0);
            return (first_one.expect("p reached 1"), peak, steps);
        }
    }
    panic!("the enter did not end");
}

/// The default spring (stiffness 60, damping ratio 0.7), as steps of an enter of the example at
/// 120 Hz and 60 Hz: where `p` first reaches 1 and where the enter ends.
const ENTER_STEPS: [(u32, u32, u32); 2] = [(120, 51, 119), (60, 26, 88)];

#[test]
fn an_enter_crosses_one_overshoots_and_settles() {
    for (hz, first_reach, end_step) in ENTER_STEPS {
        let (first_one, peak, end) = enter_steps(ISLAND_SPRING, hz);
        assert_eq!(first_one, first_reach, "{hz} Hz: first reach");
        assert!(close_to(peak, 1.0459, 1e-3), "{hz} Hz: peak {peak}");
        assert_eq!(end, end_step, "{hz} Hz: the enter ends");
    }
}

#[test]
fn the_enter_latches_on_a_pinned_step() {
    for (hz, step, at) in [(120, 46, 0.9608), (60, 23, 0.9608)] {
        let (latched, p) = latch_step(&example(), frame_ms(hz as f32));
        assert_eq!(latched, step, "{hz} Hz");
        assert!(close_to(p, at, 1e-3), "{hz} Hz: p = {p}");
    }
}

#[test]
fn an_exit_from_rest_takes_a_pinned_time() {
    // 150 ms of content fade, then the shrink to the pill.
    for (hz, steps) in [(120, 68), (60, 35)] {
        let dt = frame_ms(hz as f32);
        let geometry = example();
        let mut morph = settled(&geometry, dt);
        morph.close(false);
        assert_eq!(run(&mut morph, &geometry, dt), steps, "{hz} Hz");
        assert!(!morph.is_on_screen());
    }
}

#[test]
fn a_custom_spring_changes_the_motion() {
    let mut reaches = Vec::new();
    for (stiffness, ratio) in [(25.0, 0.7), (60.0, 0.7), (300.0, 0.7), (1_000.0, 0.5)] {
        let spring = SpringConfig::new(stiffness, ratio);
        let (first, peak, _) = enter_steps(spring, 120);
        assert_eq!(first, first_reach_step(stiffness, ratio), "{spring:?}");
        let overshoot = (-f64::from(ratio) * std::f64::consts::PI
            / (1.0 - f64::from(ratio).powi(2)).sqrt())
        .exp();
        assert!(
            close_to(peak, 1.0 + overshoot as f32, 5e-3),
            "{spring:?}: {peak}"
        );
        reaches.push(first);
    }
    assert!(
        reaches.windows(2).all(|w| w[1] < w[0]),
        "stiffer is sooner: {reaches:?}"
    );
    assert_eq!(reaches[1], 51, "the default's own reach");
}

#[test]
fn a_closed_island_keeps_its_custom_spring() {
    let (dt, geometry) = (frame_ms(120.0), example());
    for spring in [
        SpringConfig::new(25.0, 1.0),
        SpringConfig::new(1_000.0, 0.5),
    ] {
        let mut morph = Morph::with_spring(spring);
        morph.open(false);
        let first = run(&mut morph, &geometry, dt);
        assert!(morph.is_settled() && morph.progress() == 1.0, "{spring:?}");
        morph.close(false);
        run(&mut morph, &geometry, dt);
        assert!(!morph.is_on_screen());
        morph.open(false);
        assert_eq!(
            run(&mut morph, &geometry, dt),
            first,
            "{spring:?}: a second enter"
        );
    }
}

/// `SpringConfig` makes a value it cannot use usable: a stiffness that is not finite or not above
/// 0 is `SNAPPY`'s, a ratio that is not finite or negative is 1, and both are then clamped. The
/// island hands its config over as it is, so a bad one moves as the spring it becomes, and an
/// enter and an exit end within the 45 s that `SpringConfig`'s doc gives for its slowest spring.
#[test]
fn a_bad_spring_moves_as_its_sanitised_twin() {
    let snappy = SpringConfig::SNAPPY.stiffness;
    let cases = [
        (
            SpringConfig::new(f32::NAN, 0.7),
            SpringConfig::new(snappy, 0.7),
        ),
        (SpringConfig::new(0.0, 0.7), SpringConfig::new(snappy, 0.7)),
        (
            SpringConfig::new(-60.0, 0.7),
            SpringConfig::new(snappy, 0.7),
        ),
        (
            SpringConfig::new(f32::INFINITY, 0.7),
            SpringConfig::new(snappy, 0.7),
        ),
        (
            SpringConfig::new(60.0, f32::NAN),
            SpringConfig::new(60.0, 1.0),
        ),
        (SpringConfig::new(60.0, -0.5), SpringConfig::new(60.0, 1.0)),
        (
            SpringConfig::new(60.0, f32::INFINITY),
            SpringConfig::new(60.0, 1.0),
        ),
        (SpringConfig::new(1.0, 0.7), SpringConfig::new(25.0, 0.7)),
        (
            SpringConfig::new(f32::MAX, 0.7),
            SpringConfig::new(1.0e6, 0.7),
        ),
        (SpringConfig::new(60.0, 0.0), SpringConfig::new(60.0, 0.05)),
        (SpringConfig::new(60.0, 50.0), SpringConfig::new(60.0, 10.0)),
    ];
    let (dt, geometry) = (frame_ms(120.0), example());
    for (bad, sane) in cases {
        let (mut got, mut want) = (Morph::with_spring(bad), Morph::with_spring(sane));
        got.open(false);
        want.open(false);
        for step in 0..300 {
            assert_eq!(
                got.step(dt, &geometry),
                want.step(dt, &geometry),
                "{bad:?}: {step}"
            );
            let same = (got.progress(), got.velocity, got.content_level());
            assert_eq!(
                same,
                (want.progress(), want.velocity, want.content_level()),
                "{bad:?}"
            );
            assert!(same.0.is_finite() && same.1.is_finite(), "{bad:?}: finite");
        }
        run_within(&mut got, &geometry, dt, MAX_SLOW_STEPS);
        assert!(
            got.is_settled() && got.progress() == 1.0,
            "{bad:?}: {got:?}"
        );
        got.close(false);
        run_within(&mut got, &geometry, dt, MAX_SLOW_STEPS);
        assert!(!got.is_on_screen(), "{bad:?}: the exit ends");
    }
}

/// A card 840 dp of travel below the pill: a longer travel latches nearer 1, so a higher ratio
/// swings back under the latch.
fn long_travel_card() -> LayoutFrame {
    LayoutFrame {
        y: 716.0,
        ..example_card()
    }
}

/// What an enter of `card` on `spring` at 120 Hz did after the content latched: the progress at
/// the latch, the lowest raw progress, the lowest progress the shape is drawn at, and whether
/// the content's four corners were inside the drawn shape on every step.
struct AfterLatch {
    latch: f32,
    lowest_raw: f32,
    lowest_drawn: f32,
    content_inside: bool,
}

fn after_latch(spring: SpringConfig, card: LayoutFrame) -> AfterLatch {
    let (dt, geometry) = (frame_ms(120.0), geometry_for(card));
    let mut morph = Morph::with_spring(spring);
    morph.open(false);
    let mut seen: Option<AfterLatch> = None;
    for _ in 0..MAX_SLOW_STEPS {
        let running = morph.step(dt, &geometry);
        if morph.actions_enabled() {
            let drawn = morph.shape_progress();
            let shape = geometry.shape(drawn);
            let inside = content_corners(card)
                .iter()
                .all(|&(x, y)| inside_rounded(shape, x, y, 0.01));
            let after = seen.get_or_insert(AfterLatch {
                latch: morph.progress(),
                lowest_raw: f32::MAX,
                lowest_drawn: f32::MAX,
                content_inside: true,
            });
            after.lowest_raw = after.lowest_raw.min(morph.progress());
            after.lowest_drawn = after.lowest_drawn.min(drawn);
            after.content_inside &= inside;
        }
        if !running {
            return seen.expect("the content latched");
        }
    }
    panic!("the enter did not end");
}

/// The content latches once and stays, and a spring with a low damping ratio swings back under
/// the card after that. The shape is drawn at no less than the latch's progress, so the content
/// stays inside it on every step, whatever the spring. The raw spring does swing back (the
/// check that this test can fail), by the closed form `1 - exp(-2 pi z / sqrt(1 - z^2))` for
/// the lowest point after the first overshoot.
#[test]
fn the_shape_never_leaves_the_content_outside() {
    for card in [example_card(), long_travel_card()] {
        for ratio in [0.05, 0.2, 0.3] {
            let spring = SpringConfig::new(60.0, ratio);
            let after = after_latch(spring, card);
            let (z, tau) = (f64::from(ratio), std::f64::consts::TAU);
            let swing = 1.0 - (-tau * z / (1.0 - z * z).sqrt()).exp();
            assert!(
                after.lowest_raw < after.latch - 0.1
                    && close_to(after.lowest_raw, swing as f32, 0.03),
                "{spring:?}: the raw spring swings back to {} (closed form {swing})",
                after.lowest_raw
            );
            assert!(
                after.lowest_drawn >= after.latch,
                "{spring:?}: drawn {} under the latch {}",
                after.lowest_drawn,
                after.latch
            );
            assert!(
                after.content_inside,
                "{spring:?}: content outside the shape"
            );
        }
    }
}

/// On a long travel a ratio of one half swings back under the latch too, and is held by the floor.
#[test]
fn one_half_is_held_on_a_long_travel() {
    let after = after_latch(SpringConfig::new(60.0, 0.5), long_travel_card());
    assert!(after.lowest_raw < after.latch, "the raw spring swings back");
    assert!(after.lowest_drawn >= after.latch && after.content_inside);
}

/// The floor is for a spring that swings back: the default never goes under its latch, so it
/// draws at its own progress on every step of an enter and an exit, on a short and a long travel.
#[test]
fn the_default_spring_is_drawn_unchanged() {
    for card in [example_card(), long_travel_card()] {
        for hz in [120.0, 60.0] {
            let (dt, geometry) = (frame_ms(hz), geometry_for(card));
            let mut morph = Morph::new();
            morph.open(false);
            let mut closed = false;
            for step in 0..MAX_STEPS {
                let running = morph.step(dt, &geometry);
                assert_eq!(morph.shape_progress(), morph.progress(), "{hz} Hz: {step}");
                if !running && !closed {
                    morph.close(false);
                    closed = true;
                } else if !running {
                    break;
                }
            }
            assert!(closed && !morph.is_on_screen(), "{hz} Hz: the exit ended");
        }
    }
}

/// A close that starts while a low-ratio spring is under its latch holds the shape at the floor
/// while the content fades out, then shrinks it from the floor: the shape drawn never jumps to
/// where the spring is (the spring starts the shrink from the floor, at rest).
#[test]
fn a_close_under_the_floor_shrinks_from_the_floor() {
    let (dt, geometry) = (frame_ms(120.0), example());
    let mut released_under = 0;
    for drop in [0.2, 0.4, 0.6] {
        let mut morph = Morph::with_spring(SpringConfig::new(60.0, 0.05));
        morph.open(false);
        while !morph.actions_enabled() {
            morph.step(dt, &geometry);
        }
        let latch = morph.progress();
        while morph.progress() > latch - drop {
            assert!(morph.step(dt, &geometry), "the swing comes before the end");
        }
        morph.close(false);
        let mut previous = morph.shape_progress();
        assert_eq!(previous, latch, "held at the floor under the latch");
        loop {
            let before = morph;
            let running = morph.step(dt, &geometry);
            let drawn = morph.shape_progress();
            assert!((drawn - previous).abs() < 0.1, "jump {previous} to {drawn}");
            if before.content_level() > 0.0 && morph.content_level() == 0.0 {
                released_under += usize::from(before.progress() < latch - 0.1);
            }
            previous = drawn;
            if !running {
                break;
            }
        }
        assert!(!morph.is_on_screen(), "the exit ran its course");
    }
    assert!(
        released_under > 0,
        "a swing was under the floor at a release"
    );
}

/// A custom spring is judged at rest as every spring is, by `spring_toward`: within half a
/// physical pixel of the card over the travel in px (440 dp at 3.25 px per dp), when it is not
/// about to go further out. The step that settles it puts `p` at 1 exactly.
#[test]
fn a_custom_spring_ends_by_the_pixel_rule() {
    let travel_px = 440.0 * POCO_PX_PER_DP;
    let (dt, geometry) = (frame_ms(120.0), example());
    for spring in [
        SpringConfig::new(300.0, 0.7),
        SpringConfig::new(25.0, 1.0),
        SpringConfig::new(1_000.0, 0.3),
        SpringConfig::new(60.0, 0.9),
    ] {
        let mut morph = Morph::with_spring(spring);
        morph.open(false);
        let (mut x, mut v) = (0.0_f32, 0.0_f32);
        let mut snapped = None;
        for step in 1..=MAX_STEPS {
            let before = (x, v);
            let moving = spring_toward(spring, &mut x, &mut v, 1.0, (dt, dt), travel_px);
            morph.step(dt, &geometry);
            assert_eq!(
                (morph.progress(), morph.velocity),
                (x, v),
                "{spring:?}: step {step}"
            );
            if !moving {
                let (d, _) = spring.step(before.0 - 1.0, before.1, dt);
                assert!(
                    d.abs() * travel_px < 0.5,
                    "{spring:?}: {} px out",
                    d * travel_px
                );
                snapped = Some(step);
                break;
            }
            assert_ne!(x, 1.0, "{spring:?}: not at the card before the snap");
        }
        assert!(snapped.is_some(), "{spring:?}: the spring settles");
        assert_eq!((morph.progress(), morph.velocity), (1.0, 0.0), "{spring:?}");
    }
}

#[test]
fn an_enter_waits_for_the_content() {
    // A card the size of the pill: the spring has no travel and settles on the first step,
    // so the content's fade decides the end.
    let pill = example().shape(0.0).rect;
    let geometry = geometry_for(pill);
    let dt = frame_ms(120.0);
    let mut morph = Morph::new();
    morph.open(false);
    assert!(morph.step(dt, &geometry));
    assert_eq!(
        morph.progress(),
        1.0,
        "the spring settles on the first step"
    );
    assert!(morph.actions_enabled());
    for _ in 0..MAX_STEPS {
        let running = morph.step(dt, &geometry);
        assert_eq!(
            running,
            morph.content_level() < 1.0,
            "it ends as the fade ends"
        );
        if !running {
            break;
        }
    }
    assert!(morph.is_settled());
}

#[test]
fn the_content_is_hidden_until_the_latch() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut morph = Morph::new();
    morph.open(false);
    assert!(!morph.actions_enabled() && !morph.is_settled() && morph.is_on_screen());
    loop {
        morph.step(dt, &geometry);
        if morph.actions_enabled() {
            assert_eq!(
                morph.content_level(),
                0.0,
                "no pixel shows on the latch step"
            );
            break;
        }
        assert_eq!(morph.content_level(), 0.0);
    }
    morph.step(dt, &geometry);
    assert!(close_to(
        morph.content_level(),
        fade_in_level(dt / CONTENT_IN_MS as f32),
        1e-6
    ));
}

#[test]
fn a_close_fades_the_content_then_shrinks() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut morph = settled(&geometry, dt);
    morph.close(false);
    assert!(morph.is_leaving() && !morph.is_settled());
    let mut fade_ms = 0.0;
    loop {
        let held = morph;
        assert!(morph.step(dt, &geometry));
        fade_ms += dt;
        if morph.content_level() == 0.0 {
            assert!(!morph.actions_enabled(), "the actions go with the content");
            // The fade ended on this step: the shrink starts from the held shape.
            morph = held;
            break;
        }
        assert!(
            morph.actions_enabled(),
            "the actions stay enabled while they show"
        );
        assert_eq!(
            morph.progress(),
            1.0,
            "the shape holds while the content fades"
        );
    }
    assert!(close_to(fade_ms, CONTENT_OUT_MS as f32, dt), "{fade_ms} ms");
    // The shrink runs the spring from 1 towards 0; it ends on the first step at or below 0.
    let (mut p, mut v) = (1.0, 0.0);
    loop {
        (p, v) = ISLAND_SPRING.step(p, v, dt);
        let running = morph.step(dt, &geometry);
        if p <= 0.0 {
            assert!(!running && !morph.is_on_screen());
            break;
        }
        assert!(running && close_to(morph.progress(), p, 1e-6), "p = {p}");
    }
}

#[test]
fn a_close_before_the_latch_skips_the_fade() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut morph = Morph::new();
    morph.open(false);
    for _ in 0..3 {
        morph.step(dt, &geometry);
    }
    assert!(!morph.actions_enabled());
    let mut still_open = morph;
    morph.close(false);
    morph.step(dt, &geometry);
    still_open.step(dt, &geometry);
    assert!(
        morph.velocity < still_open.velocity,
        "the spring turns to 0 at once"
    );
    assert_eq!(morph.content_level(), 0.0);
    run(&mut morph, &geometry, dt);
    assert!(!morph.is_on_screen());
}

#[test]
fn a_critically_damped_exit_ends_settled() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut morph = Morph::with_spring(SpringConfig::new(ISLAND_STIFFNESS, 1.0));
    morph.open(false);
    run(&mut morph, &geometry, dt);
    assert!(morph.is_settled() && morph.progress() == 1.0);
    morph.close(false);
    let mut lowest = f32::MAX;
    for _ in 0..MAX_STEPS {
        let running = morph.step(dt, &geometry);
        if !running {
            break;
        }
        lowest = lowest.min(morph.progress());
    }
    assert!(!morph.is_on_screen(), "the exit ended");
    assert!(lowest > 0.0, "it ended by settling, not by crossing 0");
    assert!(
        !morph.step(dt, &geometry),
        "a closed island asks for no step"
    );
}

// Reversal.

#[test]
fn an_open_mid_shrink_keeps_position_and_speed() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut morph = settled(&geometry, dt);
    morph.close(false);
    while morph.progress() > 0.5 {
        morph.step(dt, &geometry);
    }
    let (p, v) = (morph.progress(), morph.velocity);
    assert!(v < 0.0, "shrinking");
    morph.open(false);
    assert_eq!(
        (morph.progress(), morph.velocity),
        (p, v),
        "the turn moves nothing"
    );
    morph.step(dt, &geometry);
    // One step moves `p` by its speed over the step, give or take the spring's pull on it.
    let pull = ISLAND_STIFFNESS * dt / 1_000.0;
    assert!((morph.progress() - p).abs() <= (v.abs() + pull) * dt / 1_000.0);
    assert!((morph.velocity - v).abs() <= pull * 1.5);
    assert!(
        !morph.actions_enabled(),
        "the content waits for the shape again"
    );
    run(&mut morph, &geometry, dt);
    assert!(morph.is_settled());
}

#[test]
fn an_open_mid_fade_out_turns_the_fade() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut morph = settled(&geometry, dt);
    morph.close(false);
    for _ in 0..4 {
        morph.step(dt, &geometry);
    }
    let level = morph.content_level();
    assert!(level > 0.0 && level < 1.0);
    morph.open(false);
    assert!(
        morph.actions_enabled(),
        "the content shows, so the actions do"
    );
    assert_eq!(morph.content_level(), level);
    morph.step(dt, &geometry);
    let expected = fade_in_level(fade_in_fraction(level) + dt / CONTENT_IN_MS as f32);
    assert!(close_to(morph.content_level(), expected, 1e-5));
    assert!(morph.content_level() > level);
}

#[test]
fn a_close_mid_fade_in_fades_from_level() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut morph = Morph::new();
    morph.open(false);
    while !morph.actions_enabled() {
        morph.step(dt, &geometry);
    }
    for _ in 0..3 {
        morph.step(dt, &geometry);
    }
    let level = morph.content_level();
    assert!(level > 0.0 && level < 1.0);
    morph.close(false);
    assert_eq!(morph.content_level(), level);
    morph.step(dt, &geometry);
    let expected = fade_out_level(fade_out_fraction(level) + dt / CONTENT_OUT_MS as f32);
    assert!(close_to(morph.content_level(), expected, 1e-5));
    assert!(morph.content_level() < level);
}

#[test]
fn end_exit_ends_only_an_exit() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut morph = Morph::new();
    morph.open(false);
    morph.step(dt, &geometry);
    let entering = morph;
    assert!(!morph.end_exit());
    assert_eq!(morph, entering, "an enter goes on");
    let mut morph = settled(&geometry, dt);
    let open = morph;
    assert!(!morph.end_exit());
    assert_eq!(morph, open, "a settled island stays");
    morph.close(false);
    morph.step(dt, &geometry);
    assert!(morph.end_exit());
    assert!(!morph.is_on_screen() && !morph.is_leaving());
    assert_eq!(morph, Morph::new());
}

#[test]
fn the_curves_and_their_inverses_agree() {
    for i in 0..=20 {
        let t = i as f32 / 20.0;
        assert!(
            close_to(fade_in_fraction(fade_in_level(t)), t, 1e-3),
            "in, t = {t}"
        );
        assert!(
            close_to(fade_out_fraction(fade_out_level(t)), t, 1e-3),
            "out, t = {t}"
        );
    }
    assert_eq!((fade_in_level(0.0), fade_in_level(1.0)), (0.0, 1.0));
    assert_eq!((fade_out_level(0.0), fade_out_level(1.0)), (1.0, 0.0));
    assert!(fade_in_level(0.5) > 0.5, "the fade in decelerates");
    assert!(fade_out_level(0.5) > 0.5, "the fade out accelerates");
}

// Reduce motion.

#[test]
fn a_reduced_open_is_settled_at_once() {
    let mut morph = Morph::new();
    morph.open(true);
    assert_eq!(morph.progress(), 1.0);
    assert_eq!(morph.content_level(), 1.0);
    assert!(morph.actions_enabled() && morph.is_settled() && !morph.is_moving());
    assert!(!morph.step(frame_ms(120.0), &example()), "no step is asked");
}

#[test]
fn a_reduced_close_is_gone_at_once() {
    let mut morph = settled(&example(), frame_ms(120.0));
    morph.close(true);
    assert!(!morph.is_on_screen() && !morph.is_moving());
    assert_eq!(morph, Morph::new());
    let mut entering = Morph::new();
    entering.open(false);
    entering.step(frame_ms(120.0), &example());
    entering.close(true);
    assert_eq!(entering, Morph::new(), "an enter cut by a reduced close");
}

// Bad values.

#[test]
fn a_zero_or_bad_frame_time_changes_nothing() {
    let geometry = example();
    let mut morph = Morph::new();
    morph.open(false);
    morph.step(frame_ms(120.0), &geometry);
    // Once while only the shape moves, once while the content fades in too.
    for _ in 0..2 {
        let before = morph;
        for dt in [0.0, -4.0, f32::NAN, f32::INFINITY] {
            assert!(morph.step(dt, &geometry), "the enter still runs");
            assert_eq!(morph, before, "dt = {dt}");
        }
        while !morph.actions_enabled() {
            morph.step(frame_ms(120.0), &geometry);
        }
        morph.step(frame_ms(120.0), &geometry);
    }
}

#[test]
fn a_nan_box_changes_nothing() {
    let mut morph = Morph::new();
    morph.open(false);
    morph.step(frame_ms(120.0), &example());
    let before = morph;
    let nan_width = Geometry::new(f32::NAN, poco_safe_area(), example_card(), POCO_PX_PER_DP);
    let nan_card = geometry_for(LayoutFrame {
        h: f32::NAN,
        ..example_card()
    });
    for geometry in [nan_width, nan_card] {
        assert!(morph.step(frame_ms(120.0), &geometry));
        assert_eq!(morph, before);
    }
    let mut closed = Morph::new();
    assert!(
        !closed.step(frame_ms(120.0), &nan_width),
        "a closed island asks for no step"
    );
}

#[test]
fn a_bad_density_or_endless_card_changes_nothing() {
    let infinite_card = geometry_for(LayoutFrame {
        y: f32::INFINITY,
        ..example_card()
    });
    let density = |px_per_dp: f32| {
        Geometry::new(WINDOW_WIDTH_DP, poco_safe_area(), example_card(), px_per_dp)
    };
    let bad = [
        density(f32::NAN),
        density(f32::INFINITY),
        density(0.0),
        density(-3.25),
        infinite_card,
    ];
    // In an enter, while the shape only moves, and in an exit.
    let mut entering = Morph::new();
    entering.open(false);
    entering.step(frame_ms(120.0), &example());
    let mut leaving = settled(&example(), frame_ms(120.0));
    leaving.close(false);
    for _ in 0..20 {
        leaving.step(frame_ms(120.0), &example());
    }
    assert!(leaving.content_level() == 0.0 && leaving.progress() < 1.0);
    for mut morph in [entering, leaving] {
        let before = morph;
        for (i, geometry) in bad.iter().enumerate() {
            assert!(
                morph.step(frame_ms(120.0), geometry),
                "geometry {i} ended it"
            );
            assert_eq!(morph, before, "geometry {i}");
        }
    }
}

#[test]
fn a_repeated_open_or_close_changes_nothing() {
    let dt = frame_ms(120.0);
    let geometry = example();
    let mut entering = Morph::new();
    entering.open(false);
    entering.step(dt, &geometry);
    let open_settled = settled(&geometry, dt);
    for before in [entering, open_settled] {
        let mut morph = before;
        morph.open(false);
        assert_eq!(morph, before, "open on an island that opens or is open");
    }
    let mut leaving = open_settled;
    leaving.close(false);
    leaving.step(dt, &geometry);
    let before = leaving;
    leaving.close(false);
    assert_eq!(leaving, before, "close on an island that closes");
}

#[test]
fn a_zero_size_card_gives_a_zero_shape() {
    let card = LayoutFrame {
        x: 195.0,
        y: 428.0,
        w: 0.0,
        h: 0.0,
    };
    let geometry = geometry_for(card);
    let shape = geometry.shape(1.0);
    assert_eq!(shape.rect, card);
    assert_eq!(shape.radius_dp, 0.0);
    let mut morph = Morph::new();
    morph.open(false);
    for _ in 0..MAX_STEPS {
        let running = morph.step(frame_ms(120.0), &geometry);
        let shape = geometry.shape(morph.progress());
        let values = [shape.rect.x, shape.rect.y, shape.rect.w, shape.rect.h];
        assert!(values.iter().all(|v| v.is_finite()) && shape.radius_dp.is_finite());
        if !running {
            break;
        }
    }
    assert!(morph.is_settled());
}

#[test]
fn a_step_before_layout_sets_no_latch() {
    let mut morph = Morph::new();
    morph.open(false);
    for _ in 0..MAX_STEPS / 10 {
        assert!(
            morph.step_before_layout(frame_ms(120.0)),
            "the enter runs on"
        );
    }
    assert!(
        morph.progress() > 0.9,
        "the spring moved: {}",
        morph.progress()
    );
    assert!(!morph.actions_enabled() && !morph.is_settled(), "{morph:?}");
    run(&mut morph, &example(), frame_ms(120.0));
    assert!(morph.is_settled() && morph.actions_enabled(), "{morph:?}");
}

#[test]
fn a_step_before_layout_still_ends_an_exit() {
    // With no box the spring is never taken as settled, so the exit ends where an exit over a
    // real box ends: on the first step at which `p` is 0 or below.
    let steps_to_end = |before_layout: bool| {
        let mut morph = settled(&example(), frame_ms(120.0));
        morph.close(false);
        let mut steps = 0;
        while steps < MAX_STEPS {
            steps += 1;
            let moving = if before_layout {
                morph.step_before_layout(frame_ms(120.0))
            } else {
                morph.step(frame_ms(120.0), &example())
            };
            if !moving {
                break;
            }
        }
        assert!(!morph.is_on_screen(), "{morph:?}");
        steps
    };
    assert_eq!(steps_to_end(true), steps_to_end(false));
}

#[test]
fn the_enter_draws_the_card_once_before_ending() {
    for hz in [60.0, 120.0] {
        let mut morph = Morph::new();
        morph.open(false);
        let mut before = morph;
        while morph.step(frame_ms(hz), &example()) {
            before = morph;
        }
        assert!(morph.is_settled(), "{hz}: {morph:?}");
        assert_eq!(
            (before.progress, before.velocity),
            (1.0, 0.0),
            "{hz}: {before:?}"
        );
        assert!(!before.is_settled(), "{hz}: drawn as the shape at the card");
    }
}

/// Just past the card and still moving out, a spring a frame moves by under half a pixel is
/// not at rest: it peaks about 0.67 px out (0.14 px plus 0.01 of the travel per second over
/// ω·e), so its end is judged by that peak.
#[test]
fn a_spring_moving_past_the_card_goes_on() {
    let geometry = example();
    let mut morph = Morph::new();
    morph.open(false);
    for _ in 0..80 {
        morph.step(frame_ms(120.0), &geometry);
    }
    assert_eq!(morph.content_level(), 1.0, "the content shows");
    (morph.progress, morph.velocity) = (1.0001, 0.01);
    assert!(morph.step(frame_ms(120.0), &geometry));
    assert!(morph.progress() > 1.0, "not snapped: {morph:?}");
    assert!(!morph.is_settled());
}
