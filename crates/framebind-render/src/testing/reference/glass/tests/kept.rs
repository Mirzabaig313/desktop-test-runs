//! A frame that keeps a glass layer's backdrop shows what a frame drawn from nothing shows.

use super::super::pass::{render_after, render_glass};
use crate::color::Rgba;
use crate::geometry::{Rect, Size};
use crate::scene::{Glass, Quad, Scene, glass_read_px};
use crate::test_support::{glass_at, lens_of, rect};
use crate::testing::reference::fuzz::SplitMix64;
use crate::testing::reference::{Image, ReferenceAtlases};

const CLEAR: Rgba = Rgba(0, 0, 0, 255);

/// How many pairs of frames the random check draws.
const PAIRS: u64 = 120;

/// Random numbers of one pair of frames.
struct Numbers(SplitMix64);

impl Numbers {
    /// A whole number from `low` up to `high`.
    fn whole(&mut self, low: u32, high: u32) -> f32 {
        (low + (self.0.next_u64() % u64::from(high - low + 1)) as u32) as f32
    }

    fn one_of(&mut self, values: &[f32]) -> f32 {
        values[(self.0.next_u64() % values.len() as u64) as usize]
    }

    fn color(&mut self) -> Rgba {
        let [r, g, b, ..] = self.0.next_u64().to_le_bytes();
        Rgba(r, g, b, 255)
    }
}

/// Glass with the identity tone and nothing drawn at its edge, so a level of its backdrop is a level of
/// the picture.
fn plain(bounds: Rect, blur_px: f32, sharp_px: f32, mix: f32) -> Glass {
    let mut glass = Glass {
        radii: [0.0; 4],
        border_width: 0.0,
        blur_px,
        sharp_px,
        mix: [mix; 2],
        tone: [0.0, 1.0, 0.0, 1.0],
        lens: lens_of(0.0),
        ..glass_at(bounds)
    };
    glass.rim.line = [0.0; 2];
    glass.rim.glow = [0.0; 2];
    glass
}

fn quad(bounds: Rect, fill: Rgba) -> Quad {
    Quad {
        bounds,
        radii: [0.0; 4],
        fill,
        border_width: 0.0,
        border: fill,
    }
}

/// A surface, and the same one a little moved, resized or with another length: the changes that can keep
/// its half-size region while its reach moves by a pixel. The reach starts on an even pixel and has an odd
/// length on both axes, so a move or a growth by one pixel stays inside the same half-size texels.
fn before_and_after(numbers: &mut Numbers, size: Size) -> [Glass; 2] {
    let blur_px = numbers.one_of(&[1.0, 2.5, 3.0, 3.5, 4.0, 5.0, 8.0, 14.0]);
    let sharp_px = numbers.one_of(&[1.0, 2.5, 4.0]);
    let mix = numbers.one_of(&[0.0, 0.5, 1.0]);
    let mut first = plain(rect(0.0, 0.0, 1.0, 1.0), blur_px, sharp_px, mix);
    let start = glass_read_px(&first) % 2.0;
    first.bounds = rect(
        2.0 * numbers.whole(8, size.w / 2 - 10) + start,
        2.0 * numbers.whole(8, size.h / 2 - 10) + start,
        2.0 * numbers.whole(0, 12) + 1.0,
        2.0 * numbers.whole(0, 12) + 1.0,
    );
    let mut second = first;
    match numbers.whole(0, 5) as u32 {
        0 => second.bounds.x += 1.0,
        1 => second.bounds.y += 1.0,
        2 => second.bounds.w += 1.0,
        3 => second.bounds.h += 1.0,
        4 => second.blur_px += numbers.one_of(&[-0.3, 0.3]),
        _ => second.sharp_px += numbers.one_of(&[-0.3, 0.3]),
    }
    [first, second]
}

/// The largest difference between two images, in levels of any channel.
fn levels_apart(a: &Image, b: &Image) -> u8 {
    let pairs = a.pixels.iter().zip(&b.pixels);
    pairs.map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

#[test]
fn a_kept_layer_is_the_fresh_one() {
    let atlases = ReferenceAtlases::new();
    let (mut kept_layers, mut wrong) = (0, Vec::new());
    for seed in 0..PAIRS {
        let mut numbers = Numbers(SplitMix64::new(seed));
        let size = Size {
            w: numbers.whole(60, 160) as u32,
            h: numbers.whole(60, 120) as u32,
        };
        let glasses = before_and_after(&mut numbers, size);
        // Columns and rows a pixel wide of any colour, so a pixel more or less in the reach shows.
        let (w, h) = (size.w as f32, size.h as f32);
        let mut under = Vec::new();
        for x in 0..size.w {
            under.push((rect(x as f32, 0.0, 1.0, h), numbers.color()));
        }
        for y in (0..size.h).filter(|y| y % 3 > 0) {
            under.push((rect(0.0, y as f32, w, 1.0), numbers.color()));
        }
        let [before, now] = glasses.map(|glass| {
            let mut scene = Scene::default();
            for &(at, color) in &under {
                scene.push_quad(quad(at, color));
            }
            scene.push_glass(glass);
            scene
        });
        let (image, kept) = render_after(&before, &now, (CLEAR, size), &atlases);
        if kept != [true] {
            continue;
        }
        kept_layers += 1;
        let apart = levels_apart(&image, &render_glass(&now, CLEAR, size, &atlases));
        if apart > 0 {
            wrong.push((seed, apart));
        }
    }
    assert_eq!(wrong, [], "(seed, levels) of {kept_layers} kept layers");
    assert!(kept_layers > PAIRS / 10, "{kept_layers} kept layers");
}
