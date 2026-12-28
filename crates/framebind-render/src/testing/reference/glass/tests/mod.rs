//! The reference blur.

mod backdrop_shader;
mod composite;
mod frames;
mod kept;
mod partial;
mod pass;
#[cfg(any(target_os = "linux", target_vendor = "apple"))]
mod pictures;
mod reads;
mod strips;

use super::{Rounding, Texels, blur, rung_of};
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::glass::DEEPEST_LEVEL;
use crate::scene::{GlassRim, Quad};
use crate::test_support::painted;
use crate::testing::reference::Image;

const NO_RIM: GlassRim = GlassRim {
    line: [0.0; 2],
    glow: [0.0; 2],
    line_px: 0.0,
    glow_px: 0.0,
    side_power: 0.0,
    floor: 0.0,
};

fn quad(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    }
}

/// No mirror or transpose symmetry.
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

#[test]
fn blur_of_a_flat_image_is_flat() {
    for colour in [
        [200, 100, 50, 255],
        [0, 0, 0, 0],
        [255, 255, 255, 255],
        [3, 77, 141, 128],
    ] {
        let image = Image::filled(Size { w: 37, h: 23 }, colour);
        for rung in 0..=DEEPEST_LEVEL {
            let blurred = blur(&image, rung);
            let flat = Image::filled(blurred.size(), colour);
            assert_eq!(blurred, flat, "{colour:?} on rung {rung}");
        }
    }
}

/// The mean of the encoded bytes, which is what the blur averages.
fn stored_mean(image: &Image) -> [f64; 4] {
    let texels = Texels::of_image(image);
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
fn blur_averages_encoded_values() {
    // In linear light the checker would blur to 188.
    let checker = painted(Size { w: 64, h: 64 }, |x, y| {
        let v = if (x + y) % 2 == 0 { 255 } else { 0 };
        [v, v, v, 255]
    });
    let [middle, _, _, alpha] = blur(&checker, 3).pixel(8, 8);
    assert!((127..=128).contains(&middle), "{middle}");
    assert_eq!(alpha, 255);
}

#[test]
fn blur_keeps_mean_within_one_level() {
    // The patch is farther than the blur's support from the image's edges, so the clamp repeats
    // only the flat ground.
    let image = painted(Size { w: 128, h: 96 }, |x, y| {
        let inside = (44..84).contains(&x) && (36..60).contains(&y);
        match (inside, (x / 2 + y / 2) % 2) {
            (false, _) => [128, 128, 128, 255],
            (true, 0) => [250, 30, 90, 255],
            (true, _) => [10, 200, 60, 255],
        }
    });
    for rung in [1, 2] {
        let (before, after) = (stored_mean(&image), stored_mean(&blur(&image, rung)));
        for c in 0..4 {
            assert!(
                (after[c] - before[c]).abs() <= 1.0,
                "rung {rung} channel {c}: {} levels from {}",
                after[c],
                before[c]
            );
        }
    }
}

#[test]
fn levels_round_like_the_target() {
    let image = gradient(93, 71);
    let texels = Texels::of_image(&image);
    for rung in 1..=DEEPEST_LEVEL {
        let rounded = rung_of(&texels, rung, Rounding::EachLevel).to_image();
        let unrounded = rung_of(&texels, rung, Rounding::Never).to_image();
        assert_ne!(rounded, unrounded, "rung {rung}: rounding changed nothing");
        assert_eq!(blur(&image, rung), rounded, "rung {rung}: 8-bit levels");
    }
    // Rung 0 has no pass.
    assert_eq!(blur(&image, 0), image);
}
