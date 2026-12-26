//! What is worked out for several pixels side by side is, to the bit, what each of them gives by
//! itself: the arithmetic as the `COLR` chapter states it, one pixel at a time, is written out here.

use super::*;
use crate::colr::canvas::{Canvas, Clip, Pixel};
use crate::colr::gradient::BESIDE;
use crate::raster::wiped::WipedBytes;

/// xorshift64: a fixed seed gives the same shapes on every run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as u32 % n
    }

    /// A whole number from -20 to 20, or now and then a fraction of one, or one so large or so small
    /// that what is worked out from it overflows to infinity, is not a number or comes to nothing.
    fn number(&mut self) -> f32 {
        if self.below(20) == 0 {
            let far = [0.0, 1e-45, 1e18, 1e30, f32::MAX][self.below(5) as usize];
            return if self.below(2) == 0 { far } else { -far };
        }
        let whole = self.below(41) as f32 - 20.0;
        if self.below(3) == 0 {
            whole / 7.0
        } else {
            whole
        }
    }

    fn point(&mut self) -> (f32, f32) {
        (self.number(), self.number())
    }

    fn transform(&mut self) -> Affine {
        let [a, b, c, d, e, f] = [(); 6].map(|()| self.number());
        Affine { a, b, c, d, e, f }
    }

    fn color(&mut self) -> Pixel {
        let alpha = [255, 255, 128, 0][self.below(4) as usize];
        let channels = [(); 3].map(|()| self.below(256) as u8);
        canvas::premultiply([channels[0], channels[1], channels[2], alpha])
    }

    /// Mostly whole coverage or none, in runs, as a shape gives.
    fn coverage(&mut self, len: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        while bytes.len() < len {
            let run = (1 + self.below(14) as usize).min(len - bytes.len());
            let kind = self.below(4);
            bytes.extend((0..run).map(|_| match kind {
                0 => 0,
                1 | 2 => 255,
                _ => self.below(256) as u8,
            }));
        }
        bytes
    }

    fn gradient(&mut self) -> Gradient {
        let radius = |rng: &mut Rng| match rng.below(12) {
            0 => rng.number().abs(),
            n => (n % 4) as f32 * 3.5,
        };
        let geometry = match self.below(5) {
            0 | 1 => Geometry::Linear {
                p0: self.point(),
                p1: self.point(),
            },
            2 => {
                // One centre, as most radial gradients have.
                let c0 = self.point();
                let (r0, r1) = (radius(self), radius(self));
                Geometry::Radial { c0, r0, c1: c0, r1 }
            }
            3 => Geometry::Radial {
                c0: self.point(),
                r0: radius(self),
                c1: self.point(),
                r1: radius(self),
            },
            _ => Geometry::Sweep {
                center: self.point(),
                start: self.below(400) as f32,
                end: self.below(400) as f32,
            },
        };
        let extend = [Extend::Pad, Extend::Repeat, Extend::Reflect][self.below(3) as usize];
        let stops = (0..=self.below(5)).map(|_| (self.below(5) as f32 / 4.0, self.color()));
        let stops: Vec<_> = stops.collect();
        Gradient {
            geometry,
            line: ColorLine::new(stops, extend),
        }
    }
}

/// `src` over `dst`, for a pixel covered as `c` says.
fn over(dst: Pixel, src: Pixel, c: u8) -> Pixel {
    let coverage = f32::from(c) / 255.0;
    let keep = 1.0 - src[3] * coverage;
    std::array::from_fn(|i| src[i] * coverage + dst[i] * keep)
}

fn bits(pixels: &[Pixel]) -> Vec<[u32; 4]> {
    pixels.iter().map(|p| p.map(f32::to_bits)).collect()
}

/// The largest t with a radius of 0 or more whose circle the point lies on.
fn radial_place(p: (f64, f64), c0: (f64, f64), cd: (f64, f64), r0: f64, dr: f64) -> Option<f64> {
    let pd = (p.0 - c0.0, p.1 - c0.1);
    let cd2 = cd.0 * cd.0 + cd.1 * cd.1;
    let a = cd2 - dr * dr;
    let b = pd.0 * cd.0 + pd.1 * cd.1 + r0 * dr;
    let c = pd.0 * pd.0 + pd.1 * pd.1 - r0 * r0;
    let r = |t: f64| r0 + t * dr;
    if a.abs() <= 1e-9 * (cd2 + dr * dr) {
        if b == 0.0 {
            return None;
        }
        return Some(c / (2.0 * b)).filter(|t| r(*t) >= 0.0);
    }
    let disc = b * b - a * c;
    if disc.is_nan() || disc < 0.0 {
        return None;
    }
    let (t1, t2) = ((b + disc.sqrt()) / a, (b - disc.sqrt()) / a);
    let (hi, lo) = if t1 >= t2 { (t1, t2) } else { (t2, t1) };
    [hi, lo].into_iter().find(|t| r(*t) >= 0.0)
}

/// Where the font-space point `p` lies along the color line of a linear or a radial gradient.
fn place(geometry: Geometry, p: (f32, f32)) -> Option<f64> {
    let wide = |p: (f32, f32)| (f64::from(p.0), f64::from(p.1));
    let p = wide(p);
    match geometry {
        Geometry::Linear { p0, p1 } => {
            let (p0, p1) = (wide(p0), wide(p1));
            let v = (p1.0 - p0.0, p1.1 - p0.1);
            let len2 = v.0 * v.0 + v.1 * v.1;
            Some((p.0 - p0.0) * (v.0 / len2) + (p.1 - p0.1) * (v.1 / len2))
        }
        Geometry::Radial { c0, r0, c1, r1 } => {
            let (c0, c1) = (wide(c0), wide(c1));
            let (r0, r1) = (f64::from(r0), f64::from(r1));
            radial_place(p, c0, (c1.0 - c0.0, c1.1 - c0.1), r0, r1 - r0)
        }
        Geometry::Sweep { .. } => unreachable!("only the others have places side by side"),
    }
}

#[test]
fn places_side_by_side_are_each_ones() {
    let mut rng = Rng(0x2026_1223);
    let mut compared = [0; 2];
    // The eights with a place for some of their pixels alone, and for none; the points and the
    // places that are infinite or not a number.
    let (mut some, mut none) = (0, 0);
    let (mut far_points, mut far_places) = (0, 0);
    for _ in 0..40_000 {
        let gradient = rng.gradient();
        let mut to_font = rng.transform();
        let mut side = 1_000;
        if rng.below(2) == 0 {
            // Close up, where the edge of a cone runs through the eight.
            side = 40;
            for v in [
                &mut to_font.a,
                &mut to_font.b,
                &mut to_font.c,
                &mut to_font.d,
            ] {
                *v /= 40.0;
            }
        }
        let Some(mut shader) = gradient.shader(to_font).filter(|s| s.has_places()) else {
            continue;
        };
        let (x, y) = (rng.below(side), rng.below(side));
        let places = shader.places(x, y).unwrap_or([f32::NAN; BESIDE]);
        match places.iter().filter(|t| t.is_nan()).count() {
            0 => {}
            BESIDE => none += 1,
            _ => some += 1,
        }
        for (i, found) in places.into_iter().enumerate() {
            let x = x + i as u32;
            let p = to_font.apply(x as f32 + 0.5, y as f32 + 0.5);
            let expected = place(gradient.geometry, p).map_or(f32::NAN, |t| t as f32);
            let is_none = expected.is_nan();
            far_points += usize::from(!(p.0.is_finite() && p.1.is_finite()));
            far_places += usize::from(expected.is_infinite());
            for found in [found, shader.place(x, y)] {
                let same = found == expected || (is_none && found.is_nan());
                assert!(same, "{:?}: {found}, {expected}", gradient.geometry);
            }
            compared[usize::from(is_none)] += 1;
        }
        if let Some(colors) = shader.colors(&places) {
            let each = places.map(|t| shader.color(t).expect("it lies between two stops"));
            assert_eq!(bits(&colors), bits(&each));
        }
    }
    assert!(
        compared[0] > 50_000 && compared[1] > 1_000,
        "{compared:?} places, and points with none"
    );
    assert!(some > 100 && none > 100, "{some} and {none} eights");
    assert!(
        far_points > 1_000 && far_places > 100,
        "{far_points} points and {far_places} places"
    );
}

/// A row painted over with a solid and with a gradient, whatever the clip covers of it.
#[test]
fn a_covered_row_is_painted_pixel_by_pixel() {
    let mut rng = Rng(7);
    for round in 0..4_000 {
        let width = 1 + rng.below(40);
        let area = Area::new(0..width, 0..1);
        let covers = if round % 5 == 0 {
            vec![255; width as usize]
        } else {
            rng.coverage(width as usize)
        };
        let clip = (round % 5 != 0).then(|| Clip::new(area, WipedBytes::copy_of(&covers), None));
        let (ground, color, gradient) = (rng.color(), rng.color(), rng.gradient());
        let mut canvas = Canvas::new(area);
        canvas.fill_solid(None, ground);
        canvas.fill_solid(clip.as_ref(), color);
        let mut each: Vec<Pixel> = covers
            .iter()
            .map(|c| over(over(canvas::CLEAR, ground, 255), color, *c))
            .collect();
        assert_eq!(bits(canvas.row(0, area)), bits(&each));
        let to_font = if round % 2 == 0 {
            flip(1)
        } else {
            rng.transform()
        };
        let Some(mut shader) = gradient.shader(to_font) else {
            continue;
        };
        canvas.fill(clip.as_ref(), &mut shader);
        for (x, (dst, c)) in each.iter_mut().zip(&covers).enumerate() {
            if let Some(src) = shader.color(shader.place(x as u32, 0)) {
                *dst = over(*dst, src, *c);
            }
        }
        assert_eq!(bits(canvas.row(0, area)), bits(&each));
    }
}

/// The coverage of a large clip is counted in parts, none of which may lose any.
#[test]
fn every_covered_pixel_is_counted() {
    for (width, height) in [(1, 1), (255, 1), (256, 1), (511, 3), (1_023, 700)] {
        let area = Area::new(0..width, 0..height);
        let mut mask = vec![1; area.pixels()];
        mask[0] = 0;
        let clip = Clip::new(area, WipedBytes::copy_of(&mask), None);
        assert_eq!(clip.covered, area.pixels() as u64 - 1);
    }
}
