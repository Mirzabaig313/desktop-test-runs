//! What the colour glyphs of a real font need of the budgets, how long they take, and a hash of
//! their pixels. Measurements, not tests: they read a clock or a font of the machine, so they are
//! ignored. `FONT=<file>` names the font; the numbers in `docs/architecture.md` §14 are those of
//! Noto Color Emoji 2.051 (`Noto-COLRv1.ttf`).

use std::time::Instant;

use super::*;
use crate::raster::work::Work;

/// Sizes over the whole range a colour glyph is drawn at: every one up to 64 px, then steps of a
/// fiftieth.
fn sizes() -> Vec<u16> {
    let mut sizes: Vec<u16> = (1..=64).collect();
    let mut px = 64;
    while px < 1_000 {
        px = (px + px / 50).min(1_000);
        sizes.push(px);
    }
    sizes
}

fn font_file() -> Vec<u8> {
    let path = std::env::var_os("FONT").expect("FONT names a font");
    std::fs::read(path).expect("the font is read")
}

/// The most the glyphs of a font take of the two budgets at one size, each with the glyph that does.
struct Needs {
    drawn: usize,
    /// The glyphs past a budget.
    refused: usize,
    outlines: (u64, u16),
    passes: (u64, u16),
    /// FNV-1a over the place, the size and the pixels of every glyph, in order.
    hash: u64,
}

fn needs(font: &Model, px: f32) -> Needs {
    let mut all = Needs {
        drawn: 0,
        refused: 0,
        outlines: (0, 0),
        passes: (0, 0),
        hash: 0xCBF2_9CE4_8422_2325,
    };
    let mut scratch = OutlineScratch::default();
    let mix = |hash: u64, b: &u8| (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3);
    for glyph in 0..font.num_glyphs() as u16 {
        let plenty = ColorWork::new(u64::MAX, u64::MAX);
        let drawn = draw_within(font, glyph, px, &mut scratch, Records::Graph, &plenty);
        let ColrGlyph::Drawn {
            w,
            h,
            left,
            top,
            rgba,
        } = drawn
        else {
            continue;
        };
        all.drawn += 1;
        let place = [glyph.into(), w as i32, h as i32, left, top];
        let place = place.map(i32::to_le_bytes).concat();
        all.hash = place.iter().chain(&rgba).fold(all.hash, mix);
        let need = |work: &Work| u64::MAX - work.left();
        let (outlines, passes) = (need(&plenty.outlines), need(&plenty.passes));
        all.outlines = all.outlines.max((outlines, glyph));
        all.passes = all.passes.max((passes, glyph));
        let budget = ColorWork::of_glyph(px);
        let fits = outlines <= budget.outlines.left() && passes <= budget.passes.left();
        all.refused += usize::from(!fits);
    }
    all
}

/// Prints the largest need of each budget at each size, its margin, and the hash of the pixels:
/// `FONT=<file> cargo test -p framebind-text --release --lib what_real_color_glyphs_need --
/// --ignored --nocapture`.
#[test]
#[ignore = "a measurement over the font of FONT: run in release with --nocapture"]
fn what_real_color_glyphs_need() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (bytes, sizes) = (font_file(), sizes());
    let (next, found) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|threads| {
        for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
            threads.spawn(|| {
                let font = model(&bytes);
                // The largest sizes take longest, so they go first.
                while let Some(&px) = sizes.iter().rev().nth(next.fetch_add(1, Ordering::Relaxed)) {
                    let needs = needs(&font, f32::from(px));
                    found.lock().expect("no thread panicked").push((px, needs));
                }
            });
        }
    });
    let mut found = found.into_inner().expect("no thread panicked");
    found.sort_by_key(|(px, _)| *px);
    let mut smallest = [(f64::INFINITY, 0); 2];
    for (px, needs) in &found {
        let budget = ColorWork::of_glyph(f32::from(*px));
        let margins = [
            budget.outlines.left() as f64 / needs.outlines.0 as f64,
            budget.passes.left() as f64 / needs.passes.0 as f64,
        ];
        for (smallest, margin) in smallest.iter_mut().zip(margins) {
            if margin < smallest.0 {
                *smallest = (margin, *px);
            }
        }
        println!(
            "{px} px: {} drawn, {} refused; outlines {} (glyph {}), {:.3} times; passes {} (glyph \
             {}), {:.3} times; pixels {:016x}",
            needs.drawn,
            needs.refused,
            needs.outlines.0,
            needs.outlines.1,
            margins[0],
            needs.passes.0,
            needs.passes.1,
            margins[1],
            needs.hash
        );
    }
    println!(
        "the smallest margins and their sizes: outlines {:?}, passes {:?}",
        smallest[0], smallest[1]
    );
}

/// Prints the median and the longest time of a glyph at three sizes, each the best of five:
/// `FONT=<file> cargo test -p framebind-text --release --lib real_color_glyph_times -- --ignored
/// --nocapture`.
#[test]
#[ignore = "a measurement over the font of FONT: run in release with --nocapture"]
fn real_color_glyph_times() {
    let font = model(&font_file());
    let mut scratch = OutlineScratch::default();
    for px in [32.0, 51.0, 100.0] {
        let mut times = Vec::new();
        for glyph in 0..font.num_glyphs() as u16 {
            let mut time = || {
                let start = Instant::now();
                let drawn = draw(&font, glyph, px, &mut scratch, Records::Graph);
                let took = start.elapsed();
                matches!(drawn, ColrGlyph::Drawn { .. }).then_some(took)
            };
            if let Some(best) = (0..5).filter_map(|_| time()).min() {
                times.push((best, glyph));
            }
        }
        times.sort();
        let (median, longest) = (times[times.len() / 2].0, times[times.len() - 1]);
        println!(
            "{px} px: {} drawn, median {median:?}, the longest {:?} (glyph {})",
            times.len(),
            longest.0,
            longest.1
        );
    }
}
