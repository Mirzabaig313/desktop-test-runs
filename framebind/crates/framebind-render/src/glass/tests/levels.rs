//! The level plan: how a sigma becomes levels and a tap offset, and how far the taps reach.

use super::super::levels::{
    DOWN_TAPS, LevelPlan, MAX_BLUR_LEVELS, MIN_BLUR_SIGMA_HALF_PX, Pass, UP_TAPS, level_plan,
    reach_px, support_px,
};
use crate::geometry::Size;
use crate::testing::reference::glass::{
    Rounding, Texels, blur_texels, composite_read, half_size_read,
};

/// Sigmas from no blur to past the deepest plan, in half-size px, in steps of a tenth.
fn sigma_sweep() -> impl Iterator<Item = f32> {
    (0..=600).map(|tenths| tenths as f32 / 10.0)
}

#[test]
fn plan_grows_with_sigma() {
    let mut last = level_plan(0.0);
    assert_eq!(last, LevelPlan::NONE);
    for sigma in sigma_sweep() {
        let plan = level_plan(sigma);
        assert!(
            (plan.levels(), plan.offset_halves()) >= (last.levels(), last.offset_halves()),
            "sigma {sigma}: {plan:?} after {last:?}"
        );
        assert!(
            support_px(plan) >= support_px(last),
            "sigma {sigma}: the support of {plan:?} is below that of {last:?}"
        );
        assert!(plan.levels() <= MAX_BLUR_LEVELS);
        last = plan;
    }
    assert_eq!(last.levels(), MAX_BLUR_LEVELS);
    // Every plan the sweep can choose, in order, has a support above the one before.
    let plans: Vec<LevelPlan> = LevelPlan::every().collect();
    for pair in plans.windows(2) {
        assert!(support_px(pair[1]) > support_px(pair[0]), "{pair:?}");
        assert!(
            pair[1].sigma_half_px() > pair[0].sigma_half_px(),
            "{pair:?}"
        );
    }
}

/// Where a bilinear tap at `position` (source texels) sits between two texel centres: a weight
/// of a multiple of 1/4 needs this fraction to be one too.
fn bilinear_fraction(position: f32) -> f32 {
    (position - 0.5).rem_euclid(1.0)
}

#[test]
fn offsets_are_whole_half_texels() {
    for plan in LevelPlan::every() {
        let offset = plan.offset_texels();
        assert_eq!((offset * 2.0).fract(), 0.0, "{plan:?}: {offset}");
        assert!(offset > 0.0, "{plan:?}");
        for (pass, taps) in [(Pass::Down, &DOWN_TAPS[..]), (Pass::Up, &UP_TAPS[..])] {
            // Every output pixel of the pass: two neighbours give both phases of an up pass.
            for out in [0.5_f32, 1.5, 2.5] {
                let centre = pass.source_centre(out);
                for tap in taps {
                    for position in [
                        centre + f32::from(tap.x) * offset,
                        centre + f32::from(tap.y) * offset,
                    ] {
                        let fraction = bilinear_fraction(position);
                        assert_eq!(
                            (fraction * 4.0).fract(),
                            0.0,
                            "{plan:?} {pass:?}: a tap at {position} weighs {fraction}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn nan_sigma_is_no_blur() {
    for sigma in [
        f32::NAN,
        -f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        -0.0,
        0.0,
    ] {
        assert_eq!(level_plan(sigma), LevelPlan::NONE, "{sigma}");
    }
    assert_eq!(LevelPlan::NONE.levels(), 1);
    assert_eq!(support_px(LevelPlan::NONE), 0.0);
}

/// The largest distance, along either axis and in texels of the image, from `(cx, cy)` to a
/// texel of `texels` that is not zero.
fn reach_of(texels: &Texels, cx: u32, cy: u32) -> u32 {
    let mut reach = 0;
    for y in 0..texels.height {
        for x in 0..texels.width {
            if texels.texel(x, y)[0] != 0.0 {
                reach = reach.max(x.abs_diff(cx)).max(y.abs_diff(cy));
            }
        }
    }
    reach
}

/// The unrounded response of `plan` to one texel of 1 at `(at, at)` in an image of side `side`.
fn impulse_response(plan: LevelPlan, side: u32, at: u32) -> Texels {
    let mut texels = Texels::zeroed(side, side);
    texels.set(at, at, [1.0; 4]);
    blur_texels(texels, plan, Rounding::Never)
}

#[test]
fn support_holds_the_impulse_response() {
    for plan in LevelPlan::every() {
        // The support is in surface px; the blur runs at half size.
        let support = support_px(plan) / 2.0;
        assert_eq!(support.fract(), 0.0, "{plan:?}: {support}");
        let support = support as u32;
        // The deepest level's texel spans this many half-size px: an impulse at each of them
        // meets every phase of every pass, on both axes at once.
        let period = 1 << (plan.levels() - 1);
        let side = 2 * (support + 2 * period) + 1;
        let start = support + period;
        let start = start - start % period;
        let mut farthest = 0;
        for phase in 0..period {
            let at = start + phase;
            let response = impulse_response(plan, side, at);
            let reach = reach_of(&response, at, at);
            assert!(reach <= support, "{plan:?} phase {phase}: reach {reach}");
            farthest = farthest.max(reach);
        }
        assert_eq!(farthest, support, "{plan:?}: the support is not reached");
    }
}

#[test]
fn blur_starts_at_the_min_sigma() {
    assert_eq!(MIN_BLUR_SIGMA_HALF_PX, 1.0);
    assert_eq!(level_plan(0.99), LevelPlan::NONE);
    assert_ne!(level_plan(1.0), LevelPlan::NONE);
}

/// How far from the asked sigma the chosen plan's own sigma may be, from the lightest plan's
/// sigma to the heaviest's: neighbouring plans lie up to about 1.43 apart.
const BETWEEN_PLANS_TOLERANCE: f32 = 0.20;

#[test]
fn plan_sigma_stays_near_between_plans() {
    let plans: Vec<LevelPlan> = LevelPlan::every().collect();
    let lightest = plans[0].sigma_half_px();
    let heaviest = plans[plans.len() - 1].sigma_half_px();
    let mut worst: f32 = 0.0;
    let mut sigma = lightest;
    while sigma <= heaviest {
        let error = (level_plan(sigma).sigma_half_px() / sigma - 1.0).abs();
        worst = worst.max(error);
        sigma += 0.01;
    }
    assert!(worst <= BETWEEN_PLANS_TOLERANCE, "{worst}");
    // The tiers' 10% does not hold between plans.
    assert!(worst > 0.19, "{worst}");
}

/// Whether the reach test covers every phase of `plan`'s grid: the cheap plans all, the deeper
/// ones (whose images are large in a debug build) at the two lightest offsets. The margins
/// `reach_px` adds do not depend on the plan, and `support_holds_the_impulse_response` covers
/// the blur's own reach for every plan.
fn reach_tested(plan: LevelPlan) -> bool {
    plan.levels() < MAX_BLUR_LEVELS || plan.offset_halves() <= 3
}

/// The response, at surface size, of one surface pixel of 1 at `(at, at)`: read at half size
/// (each half-size texel the mean of its four surface pixels), blurred by `plan` with no
/// rounding, and read back by the composite's bilinear read.
fn surface_response(plan: LevelPlan, side: u32, at: u32) -> Texels {
    let mut surface = Texels::zeroed(side, side);
    surface.set(at, at, [1.0; 4]);
    let blurred = blur_texels(half_size_read(&surface), plan, Rounding::Never);
    composite_read(&blurred, Size { w: side, h: side })
}

#[test]
fn reach_covers_half_read_blur_and_composite() {
    let plans =
        std::iter::once(LevelPlan::NONE).chain(LevelPlan::every().filter(|&p| reach_tested(p)));
    for plan in plans {
        let reach = reach_px(plan);
        assert_eq!(reach.fract(), 0.0, "{plan:?}: {reach}");
        let reach = reach as u32;
        // One texel of the deepest level spans this many surface px: an impulse at each of them
        // meets every phase of the half-size read, every pass and the composite's read.
        let period = 2 << (plan.levels() - 1);
        let side = 2 * (reach + 2 * period);
        let start = reach + period;
        let start = start - start % period;
        let mut farthest = 0;
        for phase in 0..period {
            let at = start + phase;
            let found = reach_of(&surface_response(plan, side, at), at, at);
            assert!(
                found < reach,
                "{plan:?} phase {phase}: a pixel {found} px away"
            );
            farthest = farthest.max(found);
        }
        assert_eq!(
            farthest,
            reach - 1,
            "{plan:?}: one pixel inside the reach is zero"
        );
    }
}
