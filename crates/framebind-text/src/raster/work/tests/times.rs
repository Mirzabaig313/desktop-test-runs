//! How long the costliest glyph of each kind takes, and how much of the budgets real glyphs need.
//! Measurements, not tests: they read a clock or the fonts of the machine, so they are ignored. The
//! tests beside them hold the counts, and the fuzz target `outline` the time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::fonts::{glyf, simple};
use super::*;
use crate::font::FontData;

/// The sizes measured, up to the largest a grey atlas holds.
const SIZES: [f32; 7] = [17.0, 32.0, 100.0, 200.0, 400.0, 1_000.0, 2_000.0];

/// The time "O" of `font` takes at `px`: the first time, with what read-fonts keeps from then on
/// still to be read, and the best of eleven more. `None` for a glyph that is refused.
fn times(font: &Font, px: f32, embolden: f32) -> (bool, Duration, Duration) {
    let request = RasterRequestAt { px }.of(latin_glyph('O'));
    let look = crate::weight::Raster { embolden };
    let mut is_refused = false;
    let mut draw = || {
        let mut scratch = crate::raster::RasterScratch::default();
        let start = Instant::now();
        let drawn = crate::raster::rasterise(font, &mut scratch, &request, &look);
        let took = start.elapsed();
        is_refused = matches!(drawn, Some(Raster::Refused));
        took
    };
    let first = draw();
    let best = (0..11).map(|_| draw()).min().expect("eleven draws");
    (is_refused, first, best)
}

/// A font whose "O" has so many points in a box of so many units a side.
type Shape = Box<dyn Fn(usize, i32) -> Vec<u8>>;

/// Outlines whose fill costs much.
fn shapes() -> Vec<(&'static str, Shape)> {
    /// A number from 0 to `end` that looks random, the `k`th.
    fn scattered(k: usize, end: i32) -> i32 {
        let mixed = (k as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        ((mixed ^ (mixed >> 29)) % (end as u64 + 1)) as i32
    }
    // `flags(k)` says what point k is; `at(k)` gives its place in the em.
    let shape = |flags: fn(usize) -> u8, at: fn(usize, i32) -> (i32, i32)| {
        move |n: usize, side: i32| {
            let mut g = simple([n as u16 - 1].into_iter(), 0, 0, 0, |_| 0);
            g.extend((0..n).map(flags));
            let step = |k: usize| {
                let (from, to) = (if k == 0 { (0, 0) } else { at(k - 1, side) }, at(k, side));
                ((to.0 - from.0) as i16, (to.1 - from.1) as i16)
            };
            g.extend((0..n).flat_map(|k| step(k).0.to_be_bytes()));
            g.extend((0..n).flat_map(|k| step(k).1.to_be_bytes()));
            glyf(&g, &[])
        }
    };
    const ON: fn(usize) -> u8 = |_| 1;
    const QUADS: fn(usize) -> u8 = |_| 0;
    const CUBICS: fn(usize) -> u8 = |k| if k % 3 == 0 { 1 } else { 0x80 };
    let random = |k: usize, side: i32| (scattered(2 * k, side), scattered(2 * k + 1, side));
    // An eighth of the em around a place that moves along: short curves.
    let near = |k: usize, side: i32| {
        let along = |k: usize| scattered(k, 125) + (k as i32 * 7) % (side - 125);
        (along(2 * k), along(2 * k + 1))
    };
    vec![
        ("lines", Box::new(shape(ON, random))),
        ("quadratics", Box::new(shape(QUADS, random))),
        ("cubics", Box::new(shape(CUBICS, random))),
        ("short lines", Box::new(shape(ON, near))),
        ("short quadratics", Box::new(shape(QUADS, near))),
        ("short cubics", Box::new(shape(CUBICS, near))),
        (
            "upright lines",
            Box::new(shape(ON, |k, side| {
                (
                    (k as i32 / 2 * 11) % side,
                    if k.div_ceil(2) % 2 == 0 { 0 } else { side },
                )
            })),
        ),
        (
            "level strokes",
            Box::new(shape(ON, |k, side| {
                (if k % 2 == 0 { 0 } else { side }, (k as i32 * 11) % side)
            })),
        ),
        // One contour around the whole box and a speck in it: pixels and no edges.
        (
            "a full box",
            Box::new(shape(ON, |k, side| match k % 4 {
                0 => (0, 0),
                1 => (side, 0),
                2 => (side, side),
                _ => (0, side),
            })),
        ),
    ]
}

/// Prints the longest a glyph of each kind takes in microseconds: the first draw of a font, then
/// the best of the others. `cargo test -p framebind-text --release --lib worst_glyph_times --
/// --ignored --nocapture`.
#[test]
#[ignore = "a measurement: run in release with --nocapture"]
fn worst_glyph_times() {
    let print = |what: &str, px: f32, (n, first, best): (usize, Duration, Duration)| {
        let (first, best) = (first.as_micros(), best.as_micros());
        println!("{what} at {px} px, {n} times: first {first}, best {best}");
    };
    for hostile in hostile_outlines() {
        let most = hostile.most();
        let Hostile { what, font, .. } = hostile;
        for (what, n) in [
            (what.to_owned(), most),
            (format!("REFUSED {what}"), most + 1),
        ] {
            let (_, first, best) = times(&opened(font(n)), PX, 0.0);
            print(&what, PX, (n, first, best));
        }
    }
    for (what, font) in shapes() {
        for ems in [1, 15] {
            for px in SIZES {
                for bold in [0.0, px / 48.0] {
                    // The most points that draw, by halves.
                    let at = |n: usize| {
                        let font = opened(font(n, ems * 1_000));
                        (n, times(&font, px, bold))
                    };
                    let (mut most, mut past) = (at(4), 24_000);
                    while past - most.0 > most.0 / 50 + 1 {
                        let half = at((most.0 + past) / 2);
                        if half.1.0 {
                            past = half.0;
                        } else {
                            most = half;
                        }
                    }
                    let what = format!("{what}, {ems} em, bold {}", bold > 0.0);
                    print(&what, px, (most.0, most.1.1, most.1.2));
                    let refused = at(24_000);
                    print(
                        &format!("REFUSED {what}"),
                        px,
                        (24_000, refused.1.1, refused.1.2),
                    );
                }
            }
        }
    }
}

/// The font files in `folder` and the folders in it.
fn font_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let kind = path.extension().map(|e| e.to_ascii_lowercase());
        if path.is_dir() {
            font_files(&path, found);
        } else if kind.is_some_and(|k| ["ttf", "ttc", "otf", "otc"].iter().any(|e| k == *e)) {
            found.push(path);
        }
    }
}

/// A share of a budget in thousandths, and what needs it.
type Share = (u64, String);

/// The glyphs of `font` that need the largest share of the budget for reading and of the one for
/// all, drawn at `weight` as `settings` say.
fn largest_needs(font: &Font, weight: u16, settings: OutlineSettings) -> [Share; 2] {
    let glyphs = font.call(|model| u16::try_from(model.num_glyphs()).unwrap_or(u16::MAX));
    let mut largest = [(0, String::new()), (0, String::new())];
    let (mut scratch, mut memory) = (OutlineScratch::default(), OutlineScratch::default());
    for glyph in 0..glyphs.unwrap_or(0) {
        font.call_at(weight, |model| {
            let work = Work::new(u64::MAX);
            OutlineReader::new(model).draw(
                GlyphId::new(u32::from(glyph)),
                Some(settings.px),
                |size| memory.memory(size),
                &work,
                &mut scratch.pen(),
            );
            let reading = u64::MAX - work.left();
            fill(&mut scratch, settings, &work);
            let needs = [
                (reading, READING),
                (u64::MAX - work.left(), budget(settings.px)),
            ];
            for (largest, (need, of)) in largest.iter_mut().zip(needs) {
                if need * 1_000 / of > largest.0 {
                    *largest = (need * 1_000 / of, format!("{need} of {of}, glyph {glyph}"));
                }
            }
        });
    }
    largest
}

/// Prints the glyph that needs the largest share of each budget at each size: at the regular
/// weight, at both ends of a `wght` axis, and with synthetic bold. `FONTS=<folder>[:<folder>]`
/// names the fonts; the 814 faces of macOS take about 15 minutes in a release build. A font with
/// a `COLR` table is left out: many of its glyphs are shapes that its colour glyphs are painted
/// from, which no text names and another budget pays for.
#[test]
#[ignore = "a measurement over the fonts of FONTS: run in release with --nocapture"]
fn what_real_glyphs_need() {
    const LOOKS: [(&str, u16, bool); 4] = [
        ("regular", 400, false),
        ("lightest", 1, false),
        ("heaviest", 1_000, false),
        ("synthetic bold", 400, true),
    ];
    let mut files = Vec::new();
    for folder in std::env::var("FONTS")
        .expect("FONTS names folders")
        .split(':')
    {
        font_files(Path::new(folder), &mut files);
    }
    let most: Mutex<BTreeMap<(usize, u32), [Share; 2]>> = Mutex::default();
    let measure = |font: &Font, name: &str| {
        if matches!(
            font.color_format(),
            ColorFormat::Layers | ColorFormat::ColrV1
        ) {
            return;
        }
        let varies = font.call(crate::weight::has_wght_axis).unwrap_or(false);
        for (look, (_, weight, is_bold)) in LOOKS.into_iter().enumerate() {
            if weight != 400 && !varies {
                continue;
            }
            for px in SIZES {
                let settings = OutlineSettings {
                    px,
                    offset_px: 0.0,
                    embolden_px: if is_bold { px / 48.0 } else { 0.0 },
                    max_side_px: 2_048,
                };
                let needs = largest_needs(font, weight, settings);
                let mut most = most.lock().expect("no thread panicked");
                let most = most.entry((look, px as u32)).or_default();
                for (most, (share, what)) in most.iter_mut().zip(needs) {
                    if share > most.0 {
                        *most = (share, format!("{what} of {name}"));
                    }
                }
            }
        }
    };
    let (next, faces) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|threads| {
        for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
            threads.spawn(|| {
                while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let data = FontData::from(std::fs::read(path).expect("the file is read"));
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let open = |index| Font::from_data(data.clone(), index).ok();
                    for (index, font) in (0..).map_while(open).enumerate() {
                        measure(&font, &format!("{name} {index}"));
                        faces.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });
    println!("{} faces", faces.into_inner());
    for ((look, px), [reading, all]) in most.into_inner().expect("no thread panicked") {
        println!(
            "{} at {px} px: read {}; all {}",
            LOOKS[look].0, reading.1, all.1
        );
    }
}
