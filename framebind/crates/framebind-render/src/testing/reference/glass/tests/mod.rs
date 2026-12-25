//! The reference blur: flat stays flat, the mean holds, the plan's sigma is the asked one, and
//! each level is rounded as the target stores it. The glass shader's replica, the backdrop
//! variants and the whole pass are tested in the folder's other files.

mod backdrop_shader;
mod composite;
mod frames;
mod pass;

use super::{Rounding, Texels, blur, blur_texels};
use crate::geometry::Size;
use crate::glass::{LevelPlan, level_plan};
use crate::test_support::painted;
use crate::testing::reference::Image;

/// A smooth ramp in every channel with no mirror or transpose symmetry.
fn gradient(width: u32, height: u32) -> Image {
    painted(
        Size {
            w: width,
            h: height,
        },
        |x, y| {
            let r = (x * 255 / width.max(1)) as u8;
            let g = ((y * y) * 255 / (height * height).max(1)) as u8;
            let b = ((x + 2 * y) * 255 / (width + 2 * height)) as u8;
            [r, g, b, 255]
        },
    )
}

/// The plans of the three glass tiers (12, 22 and 28 dp) at 2x and 3x, as sigmas at half size.
const TIER_SIGMAS_HALF_PX: [f32; 6] = [12.0, 18.0, 22.0, 33.0, 28.0, 42.0];

#[test]
fn blur_of_a_flat_image_is_flat() {
    for colour in [
        [200, 100, 50, 255],
        [0, 0, 0, 0],
        [255, 255, 255, 255],
        [3, 77, 141, 128],
    ] {
        let image = Image::filled(Size { w: 37, h: 23 }, colour);
        for sigma in [2.0, 7.0, 12.0, 42.0] {
            let blurred = blur(&image, level_plan(sigma));
            assert_eq!(blurred, image, "{colour:?} at sigma {sigma}");
        }
    }
}

/// The mean of each channel of `image` in linear light (alpha as it is), in levels of 1/255.
fn linear_mean(image: &Image) -> [f64; 4] {
    let texels = Texels::decoded(image);
    let mut sum = [0.0f64; 4];
    for y in 0..texels.height {
        for x in 0..texels.width {
            let texel = texels.texel(x, y);
            for c in 0..4 {
                sum[c] += f64::from(texel[c]);
            }
        }
    }
    let count = f64::from(texels.width * texels.height);
    sum.map(|s| s / count * 255.0)
}

#[test]
fn blur_keeps_mean_within_one_level() {
    // A patch of content on a flat ground, its edges farther than the support from the image's
    // edges: the clamp at the edge then repeats only the ground, which a blur keeps as it is.
    let image = painted(Size { w: 121, h: 97 }, |x, y| {
        let inside = (40..81).contains(&x) && (36..61).contains(&y);
        match (inside, (x / 2 + y / 2) % 2) {
            (false, _) => [128, 128, 128, 255],
            (true, 0) => [250, 30, 90, 255],
            (true, _) => [10, 200, 60, 255],
        }
    });
    for sigma in [3.0, 8.0] {
        let plan = level_plan(sigma);
        let (before, after) = (linear_mean(&image), linear_mean(&blur(&image, plan)));
        for c in 0..4 {
            assert!(
                (after[c] - before[c]).abs() <= 1.0,
                "{plan:?} channel {c}: {} levels from {}",
                after[c],
                before[c]
            );
        }
    }
}

/// The second moment along x of `texels` about `centre`, as a standard deviation.
fn spread_x(texels: &Texels, centre: u32) -> f64 {
    let (mut weight, mut moment) = (0.0f64, 0.0f64);
    for y in 0..texels.height {
        for x in 0..texels.width {
            let v = f64::from(texels.texel(x, y)[0]);
            let dx = f64::from(x) - f64::from(centre);
            weight += v;
            moment += v * dx * dx;
        }
    }
    (moment / weight).sqrt()
}

/// How far from the asked sigma the plan's response may be, as a fraction of the sigma.
const SIGMA_TOLERANCE: f64 = 0.10;

/// The unrounded response of `plan` to one texel at the centre of a level large enough to hold
/// it, measured as the standard deviation along x.
fn measured_sigma(plan: LevelPlan, sigma: f32) -> f64 {
    let side = 2 * (sigma as u32 * 5) + 17;
    let centre = side / 2;
    let mut texels = Texels::zeroed(side, side);
    texels.set(centre, centre, [1.0; 4]);
    spread_x(&blur_texels(texels, plan, Rounding::Never), centre)
}

#[test]
fn plan_matches_gaussian_sigma() {
    for sigma in TIER_SIGMAS_HALF_PX {
        let plan = level_plan(sigma);
        let measured = measured_sigma(plan, sigma);
        let error = (measured - f64::from(sigma)).abs() / f64::from(sigma);
        assert!(
            error <= SIGMA_TOLERANCE,
            "sigma {sigma}: {plan:?} spreads {measured:.2}, {:.1}% off",
            error * 100.0
        );
    }
}

/// How far from the asked sigma a plan's response may be between two plans: the plans' sigmas
/// lie up to about 1.43 apart (`LevelPlan::every`), and the nearest by ratio is off by up to the
/// square root of that, less 1, about 19.7%.
const BETWEEN_PLANS_TOLERANCE: f64 = 0.20;

#[test]
fn worst_sigma_between_plans_within_twenty_percent() {
    // Just past the geometric middle of each pair of neighbouring plans, the heavier plan is
    // chosen and lies farthest above the asked sigma; the worst of these is measured.
    let plans: Vec<LevelPlan> = LevelPlan::every().collect();
    let worst = plans
        .windows(2)
        .map(|pair| (pair[0].sigma_half_px() * pair[1].sigma_half_px()).sqrt() * 1.001)
        .max_by(|a, b| {
            let error = |s: f32| level_plan(s).sigma_half_px() / s;
            error(*a).total_cmp(&error(*b))
        })
        .expect("more than one plan");
    let plan = level_plan(worst);
    let measured = measured_sigma(plan, worst);
    let error = (measured - f64::from(worst)).abs() / f64::from(worst);
    assert!(
        error > SIGMA_TOLERANCE && error <= BETWEEN_PLANS_TOLERANCE,
        "sigma {worst}: {plan:?} spreads {measured:.2}, {:.1}% off",
        error * 100.0
    );
}

#[test]
fn levels_round_like_the_target() {
    let image = gradient(93, 71);
    for sigma in TIER_SIGMAS_HALF_PX {
        let plan = level_plan(sigma);
        let rounded = blur_texels(Texels::decoded(&image), plan, Rounding::EachLevel).encoded();
        let unrounded = blur_texels(Texels::decoded(&image), plan, Rounding::Never).encoded();
        assert_ne!(
            rounded, unrounded,
            "{plan:?}: rounding each level changed nothing"
        );
        assert_eq!(
            blur(&image, plan),
            rounded,
            "{plan:?}: the reference keeps the 8-bit levels"
        );
    }
    // One level and no pass: the copy as it is.
    assert_eq!(blur(&image, LevelPlan::NONE), image);
}
