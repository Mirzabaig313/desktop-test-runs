//! The two reads of a glass surface: what each shows, how they mix, which one the lens bends, and
//! that no length changes the glass with a step.

use super::super::pass::render_glass;
use super::{NO_RIM, quad};
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::scene::{Glass, GlassLens, Scene};
use crate::test_support::{glass_at, lens_of, rect};
use crate::testing::reference::{Image, ReferenceAtlases};

const SURFACE: Size = Size { w: 240, h: 120 };
const BLACK: Rgba = Rgba(0, 0, 0, 255);
const WHITE: Rgba = Rgba(255, 255, 255, 255);
const BAR: Rect = rect(40.0, 30.0, 120.0, 60.0);

/// The identity tone, no lens, rim or border.
fn plain(blur_px: f32, sharp_px: f32, mix: [f32; 2]) -> Glass {
    Glass {
        radii: [0.0; 4],
        border_width: 0.0,
        border: Rgba(0, 0, 0, 0),
        blur_px,
        sharp_px,
        tone: [0.0, 1.0, 0.0, 1.0],
        mix,
        lens: lens_of(0.0),
        rim: NO_RIM,
        ..glass_at(BAR)
    }
}

/// White and black stripes `width` px wide, then `g`.
fn over_stripes(g: Glass, width: f32) -> Image {
    over_stripes_from(g, width, 0.0)
}

/// [`over_stripes`] with the stripes moved right by `by`.
fn over_stripes_from(g: Glass, width: f32, by: f32) -> Image {
    let mut scene = Scene::default();
    scene.push_quad(quad(rect(0.0, 0.0, 240.0, 120.0), BLACK));
    let mut x = by - 2.0 * width;
    while x < 240.0 {
        scene.push_quad(quad(rect(x, 0.0, width, 120.0), WHITE));
        x += 2.0 * width;
    }
    scene.push_glass(g);
    render_glass(&scene, BLACK, SURFACE, &ReferenceAtlases::new())
}

/// In levels of any channel, over the bar's pixels.
fn largest_change(a: &Image, b: &Image) -> u8 {
    let mut most = 0;
    for y in 30..90 {
        for x in 40..160 {
            let (p, q) = (a.pixel(x, y), b.pixel(x, y));
            for c in 0..3 {
                most = most.max(p[c].abs_diff(q[c]));
            }
        }
    }
    most
}

/// On the bar's middle row, in levels.
fn contrast(image: &Image) -> u8 {
    let row = (40..160).map(|x| image.pixel(x, 60)[0]);
    let (low, high) = row.fold((255, 0), |(low, high), v| (low.min(v), high.max(v)));
    high - low
}

#[test]
fn a_wider_sharp_read_shows_less() {
    // Lines 4 px wide, 8 px apart, as the strokes of text: whole in the backdrop, weaker with each
    // wider read. That is close to the finest pattern the first smaller level holds, and what is
    // left depends on where it lies, so each read counts at its strongest place.
    let shown: Vec<u8> = [1.0, 2.0, 3.0, 5.2, 8.0, 10.6]
        .into_iter()
        .map(|sharp_px| {
            let glass = plain(40.0, sharp_px, [1.0; 2]);
            let at = |by: u8| contrast(&over_stripes_from(glass, 4.0, f32::from(by)));
            (0..8).map(at).max().expect("eight places")
        })
        .collect();
    assert_eq!(shown[0], 255);
    assert_eq!(shown[1], shown[0], "up to 2 px it is the backdrop as it is");
    assert!(shown.windows(2).all(|w| w[1] <= w[0]), "{shown:?}");
    assert!(shown[2] < shown[1] && shown[5] <= 2, "{shown:?}");
}

#[test]
fn sharp_and_blur_mix_in_srgb() {
    // Mixed half and half, the glass is the mean of the two reads in bytes. In linear light it
    // would be far above.
    let only_s = over_stripes(plain(24.0, 1.0, [1.0; 2]), 6.0);
    let only_w = over_stripes(plain(24.0, 1.0, [0.0; 2]), 6.0);
    let half = over_stripes(plain(24.0, 1.0, [0.5; 2]), 6.0);
    let mut widest = 0;
    for y in 30..90 {
        for x in 40..160 {
            let (s, w, got) = (only_s.pixel(x, y), only_w.pixel(x, y), half.pixel(x, y));
            for c in 0..3 {
                widest = widest.max(s[c].abs_diff(w[c]));
                let mean = (f32::from(s[c]) + f32::from(w[c])) / 2.0;
                assert!(
                    (f32::from(got[c]) - mean).abs() <= 1.5,
                    "({x}, {y}): {got:?} for {s:?} and {w:?}"
                );
            }
        }
    }
    assert!(widest > 120, "the reads differ by {widest}");
}

#[test]
fn lens_bends_the_blur_by_its_share() {
    // A white band just outside the bar's left edge. The lens reads 40 px further in, so a bent
    // blur loses the band's light, and a straight one does not.
    let edge = |blur_share: f32| {
        let mut scene = Scene::default();
        scene.push_quad(quad(rect(0.0, 0.0, 240.0, 120.0), BLACK));
        scene.push_quad(quad(rect(0.0, 0.0, 40.0, 120.0), WHITE));
        let lens = GlassLens {
            band_px: 28.0,
            curve_px: 30.0,
            blur_share,
        };
        scene.push_glass(Glass {
            lens,
            ..plain(20.0, 1.0, [0.0; 2])
        });
        let image = render_glass(&scene, BLACK, SURFACE, &ReferenceAtlases::new());
        image.pixel(40, 60)[0]
    };
    let (straight, half, bent) = (edge(0.0), edge(0.5), edge(1.0));
    assert!(straight > 110 && bent < 40, "{straight}, {half}, {bent}");
    assert!((bent + 10..straight - 10).contains(&half), "{half}");
}

/// The values at slider `t` between two anchors.
fn between(t: f32, (blur, sharp, mix): (f32, f32, [f32; 2]), to: (f32, f32, [f32; 2])) -> Glass {
    let at = |a: f32, b: f32| a + (b - a) * t;
    plain(
        at(blur, to.0),
        at(sharp, to.1),
        [at(mix[0], to.2[0]), at(mix[1], to.2[1])],
    )
}

/// The largest step between two neighbouring slider values, over the mean step of the sweep.
const MAX_STEP_RATIO: f32 = 3.0;

/// For the 8-bit rounding of each pass.
const MAX_STEP_SLACK: f32 = 3.0;

#[test]
fn neighbouring_slider_values_differ_little() {
    // The two sweeps that move a length across rungs: Clear from the middle to 0.75, and a surface
    // that grows from a bar to a sheet.
    let sweeps = [
        ((5.2, 1.0, [0.48; 2]), (34.0, 4.0, [0.54; 2])),
        ((32.0, 1.0, [1.0, 0.34]), (68.0, 10.6, [0.67, 0.53])),
    ];
    for (from, to) in sweeps {
        for stripes in [3.0, 8.0] {
            let images: Vec<Image> = (0..=5)
                .map(|step| over_stripes(between(step as f32 * 0.2, from, to), stripes))
                .collect();
            let steps: Vec<f32> = images
                .windows(2)
                .map(|w| f32::from(largest_change(&w[0], &w[1])))
                .collect();
            let mean = steps.iter().sum::<f32>() / steps.len() as f32;
            let most = steps.iter().copied().fold(0.0, f32::max);
            assert!(
                most <= MAX_STEP_RATIO * mean + MAX_STEP_SLACK,
                "{from:?} to {to:?} over {stripes} px: {steps:?}"
            );
        }
    }
}

#[test]
fn a_length_crosses_a_rung_with_no_step() {
    // Just under and over each rung's sigma the glass reads other rungs, which may show the
    // rounding of the passes at most.
    for sigma in [2.0, 5.228, 10.599, 21.268, 42.572] {
        for (sharp, mix) in [(false, [0.0; 2]), (true, [1.0; 2])] {
            let image = |sigma: f32| {
                let g = if sharp {
                    plain(60.0, sigma, mix)
                } else {
                    plain(sigma, 1.0, mix)
                };
                over_stripes(g, 8.0)
            };
            let change = largest_change(&image(sigma - 0.004), &image(sigma + 0.004));
            assert!(change <= 2, "{sigma} px, sharp {sharp}: {change} levels");
        }
    }
}
