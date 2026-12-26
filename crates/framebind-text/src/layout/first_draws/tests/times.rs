//! What new glyphs take, beside what is counted for them. Measurements, not tests: they read a
//! clock, and some the fonts of the machine.

use std::time::Instant;

use super::*;
use crate::atlas::Bitmap;
use crate::raster::png::tests::encode::{Deflate, Spec, png};
use crate::raster::png::tests::spec;
use crate::raster::png::{Checksums, decode_with};

/// Prints the units counted for `what` and the best time of nine runs of `run`, each on what
/// `make` gives.
fn compare<S>(what: &str, mut make: impl FnMut() -> S, mut run: impl FnMut(&mut S) -> u64) {
    let (mut best, mut units) = (u64::MAX, 0);
    for _ in 0..9 {
        let mut state = make();
        let start = Instant::now();
        units = run(&mut state);
        best = best.min(start.elapsed().as_nanos() as u64);
    }
    let share = units as f64 / best as f64;
    println!("{what}: {units} units, {best} ns, {share:.2} units a ns");
}

/// `n` bytes that look random, or a slow ramp.
fn bytes(n: u32, is_noise: bool) -> Vec<u8> {
    let mixed = |i: u32| {
        let x = (u64::from(i) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        ((x ^ (x >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 40) as u8
    };
    let ramp = |i: u32| (i / 997) as u8;
    (0..n)
        .map(|i| if is_noise { mixed(i) } else { ramp(i) })
        .collect()
}

fn bitmap(side: u32, bpp: u32) -> Bitmap {
    Bitmap {
        w: side,
        h: side,
        left: 0,
        top: 0,
        data: vec![1; (side * side * bpp) as usize],
    }
}

/// An atlas of `side` px whose next bitmap needs one twice as large.
fn atlas_that_grows(side: u32, bpp: u32) -> GlyphAtlas {
    let mut atlas = match bpp {
        1 => GlyphAtlas::new(side, 2 * side),
        _ => GlyphAtlas::new_color(side, 2 * side),
    };
    atlas.insert(IconKey { icon: 0, px: 1 }, bitmap(side - 2, bpp));
    atlas.take_uploads();
    atlas.take_work();
    atlas
}

/// A full grey atlas half of whose entries are stale.
fn atlas_that_repacks() -> GlyphAtlas {
    let mut atlas = GlyphAtlas::new(MAX_GREY_ATLAS_PX, MAX_GREY_ATLAS_PX);
    for icon in 0.. {
        if atlas
            .insert(IconKey { icon, px: 1 }, bitmap(24, 1))
            .is_none()
        {
            break;
        }
    }
    for _ in 0..3 {
        atlas.begin_frame();
    }
    for icon in 0..atlas.len() as u32 / 2 {
        atlas.get(IconKey { icon, px: 1 });
    }
    atlas.take_uploads();
    atlas.take_work();
    atlas
}

/// `cargo test -p framebind-text --release --lib first_draws -- --ignored --nocapture
/// --test-threads=1`.
#[test]
#[ignore = "a measurement: run in release with --nocapture"]
fn bitmap_and_atlas_times() {
    for (color_type, channels) in [(6, 4), (0, 1)] {
        for is_noise in [true, false] {
            for deflate in [Deflate::Stored, Deflate::Dynamic] {
                let rows = bytes(400 * 300 * channels, is_noise);
                let file = png(&Spec {
                    filters: &[4],
                    deflate,
                    ..spec(400, 300, color_type, 8, &rows)
                });
                let what = format!("PNG of {channels} channels, noise {is_noise}, {deflate:?}");
                compare(
                    &what,
                    || (),
                    |()| {
                        let work = Work::unbounded();
                        let read = decode_with(&file, 400, 300, Checksums::Verify, &work);
                        assert!(read.is_ok());
                        work.spent()
                    },
                );
            }
        }
    }
    let grow = |atlas: &mut GlyphAtlas| {
        let bpp = atlas.bytes_per_pixel();
        let put = atlas.insert(
            IconKey {
                icon: 1 << 20,
                px: 1,
            },
            bitmap(40, bpp),
        );
        assert!(put.is_some());
        atlas.take_work()
    };
    for (side, bpp) in [(512, 1), (1_024, 1), (512, 4)] {
        let what = format!("an atlas of {side} px and {bpp} bytes a pixel grows");
        compare(&what, || atlas_that_grows(side, bpp), grow);
    }
    compare(
        "a full atlas is packed again",
        atlas_that_repacks,
        |atlas| {
            assert!(
                atlas
                    .insert(
                        IconKey {
                            icon: 1 << 20,
                            px: 1
                        },
                        bitmap(24, 1)
                    )
                    .is_some()
            );
            atlas.take_work()
        },
    );
}

/// Prints the frames that the page of `make` takes with each budget, and the longest of them.
fn print_frames(mut make: impl FnMut() -> (TextPainter, TextLayout)) {
    for draws in [FirstDraws::Frame, FirstDraws::Window] {
        let (mut painter, layout) = make();
        let (mut frames, mut longest, mut most) = (0, 0, 0);
        loop {
            painter.begin_frame(draws);
            painter.take_uploads();
            let start = Instant::now();
            painter.draw_layout(&mut Scene::default(), &layout, AT, INK);
            longest = longest.max(start.elapsed().as_micros());
            most = most.max(painter.frame_work.spent());
            frames += 1;
            if !painter.owes_glyphs() {
                break;
            }
        }
        println!("    {draws:?}: {frames} frames, at most {longest} us and {most} units");
    }
}

/// The first draw of pages of real text and of hostile glyphs, and of an icon.
#[test]
#[ignore = "a measurement over the fonts of macOS: run in release with --nocapture"]
fn page_times() {
    let text = |start: u32, step: u32, n: usize| -> String {
        let all = (0..).map(|i| start + i * step);
        all.filter_map(char::from_u32).take(n).collect()
    };
    let folder = std::path::Path::new("/System/Library/Fonts");
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let hiragino = files
        .map(|file| file.path())
        .find(|path| path.to_string_lossy().contains("W3.ttc"))
        .unwrap_or_default();
    let emoji = folder.join("Apple Color Emoji.ttc");
    let pages = [
        (
            "95 Latin letters",
            folder.join("Geneva.ttf"),
            (' '..='~').collect(),
        ),
        ("300 kanji", hiragino.clone(), text(0x4E00, 7, 300)),
        ("800 kanji", hiragino, text(0x4E00, 7, 800)),
        (
            "300 syllables",
            folder.join("AppleSDGothicNeo.ttc"),
            text(0xAC00, 13, 300),
        ),
        ("40 emoji", emoji.clone(), text(0x1F600, 1, 40)),
        ("80 emoji", emoji, text(0x1F400, 1, 80)),
    ];
    for (what, path, text) in pages {
        let Ok(file) = std::fs::read(&path) else {
            continue;
        };
        for px in [17.0, 34.0, 51.0, 100.0] {
            let make = || {
                let font = Font::from_bytes(file.clone(), 0).expect("the font loads");
                let mut painter = TextPainter::new(font);
                let layout = painter.layout(&text, &TextStyle::new(px), Some(px * 22.0));
                painter.begin_frame(FirstDraws::All);
                (painter, layout)
            };
            compare(&format!("{what} at {px} px"), make, |(painter, layout)| {
                painter.draw_layout(&mut Scene::default(), layout, (4.0, 4.0), INK);
                painter.frame_work.spent()
            });
            print_frames(make);
        }
    }
    let text = kanji(1_000);
    println!("1,000 hostile glyphs at 32 px");
    print_frames(|| {
        let mut p = TextPainter::new(hostile_font(&text, HOSTILE_POINTS));
        let layout = page(&mut p, &text, 32.0);
        (p, layout)
    });
    const SEARCH: IconData = IconData::new(
        "search",
        24.0,
        &["m21 21-4.34-4.34", "M3 11a8 8 0 1 0 16 0a8 8 0 1 0 -16 0"],
        Some(2.0),
    );
    for px in [48, 200] {
        compare(
            &format!("an icon at {px} px"),
            crate::raster::fill::FillGrid::default,
            |grid| {
                let work = Work::unbounded();
                assert!(icon::rasterise(&SEARCH, px, grid, &work).is_ok());
                work.spent()
            },
        );
    }
}
