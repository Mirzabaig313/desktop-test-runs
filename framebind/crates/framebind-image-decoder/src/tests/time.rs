//! How long a decode can run between two looks at its budget, where neither a cancel nor the time
//! stops it: the largest files the limits allow, of the costliest kinds. The times are this
//! machine's, so nothing is held to them. By hand, from `framebind/`:
//!
//! `cargo test --release -p framebind-image-decoder --lib time -- --ignored --nocapture`

use std::cell::Cell;
use std::time::{Duration, Instant};

use framebind_core::image::{DecodeAsk, ImageDecoder};
use framebind_core::plugin::CancelToken;

use super::files::{
    Coefficients, GifFrame, LowBits, Scans, costly_lossy, empty_blocks_zlib, gif, ihdr, jpeg,
    lossless_head, png_of, put_code_of_two, put_single_code, riff, vp8x, webp_chunk, zeros_zlib,
};
use crate::RustDecoder;
use crate::budget::Limits;

thread_local! {
    static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    static LONGEST: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// The system's clock, which keeps the longest time between two looks.
fn noting_clock() -> Instant {
    let now = Instant::now();
    if let Some(last) = LAST.replace(Some(now)) {
        LONGEST.set(LONGEST.get().max(now - last));
    }
    now
}

/// Lossless data of `sides` with no pixel written, only one colour named: a predictor of this mode,
/// a colour factor and green taken from the others, each worked out for every pixel at the end.
fn flat_lossless(sides: (u32, u32), mode: u32) -> Vec<u8> {
    let mut bits = lossless_head(sides, true);
    let put_small = |bits: &mut LowBits, greens: (u32, u32)| {
        // Blocks of 512 pixels, all of the second green: a bit each, and no cache.
        bits.put(7, 3);
        bits.put(0, 1);
        put_code_of_two(bits, greens.0, greens.1);
        for _ in 0..4 {
            put_single_code(bits, 3);
        }
        for _ in 0..sides.0.div_ceil(512) * sides.1.div_ceil(512) {
            bits.put(1, 1);
        }
    };
    for kind in 0..2 {
        bits.put(1, 1);
        bits.put(kind, 2);
        put_small(&mut bits, (0, if kind == 0 { mode } else { 9 }));
    }
    bits.put(1, 1);
    bits.put(2, 2);
    // No more transforms, no cache, one group.
    bits.put(0, 3);
    for symbol in [1, 2, 3, 0, 0] {
        put_single_code(&mut bits, symbol);
    }
    bits.bytes
}

fn costly_files() -> Vec<(String, Vec<u8>)> {
    let color = |x: usize, y: usize| [x as u8, y as u8, (x ^ y) as u8];
    let png = |sides, color, interlaced, data: &[u8]| {
        png_of(&[
            (b"IHDR", &ihdr(sides, 8, color, interlaced)),
            (b"IDAT", data),
        ])
    };
    let mut files = vec![
        (
            "png, 108 MP".to_owned(),
            png((10_800, 10_000), 6, false, &zeros_zlib(43_201 * 10_000)),
        ),
        (
            "png, interlaced, 60 MP".to_owned(),
            png((8_000, 7_500), 6, true, &zeros_zlib(300_000_000)),
        ),
        (
            "png, 30 MB of empty blocks".to_owned(),
            png((4, 4), 6, false, &empty_blocks_zlib(30_000_000)),
        ),
        (
            "jpeg, 108 MP".to_owned(),
            jpeg((10_800, 10_000), Scans::Together, color),
        ),
        (
            "jpeg, progressive, 27 MP".to_owned(),
            jpeg((6_000, 4_500), Scans::Progressive, color),
        ),
        (
            "jpeg in scans, 16 MP".to_owned(),
            jpeg((4_600, 3_500), Scans::Apart, color),
        ),
    ];
    for mode in [1, 11, 13] {
        let data = flat_lossless((8_000, 7_500), mode);
        files.push((
            format!("webp, lossless, 60 MP, predictor {mode}"),
            riff(&[(b"VP8L", &data)]),
        ));
    }
    for (coefficients, sides) in [
        (Coefficients::Zero, (6_400, 5_584)),
        (Coefficients::One, (5_120, 4_304)),
        (Coefficients::Largest, (2_752, 2_496)),
    ] {
        let file = costly_lossy(sides, coefficients);
        let megapixels = f64::from(sides.0 * sides.1) / 1e6;
        let megabytes = file.len() as f64 / 1e6;
        files.push((
            format!("webp, lossy, {megapixels:.1} MP, {megabytes:.1} MB, {coefficients:?}"),
            file,
        ));
    }
    // An alpha channel of one level behind the lossy picture.
    let sides = (4_096, 4_000);
    let lossy = webp_chunk(&costly_lossy(sides, Coefficients::Zero), b"VP8 ");
    let alpha = [&[1][..], &flat_lossless(sides, 11)[5..]].concat();
    files.push((
        "webp, lossy, 16.4 MP, with alpha".to_owned(),
        riff(&[
            (b"VP8X", &vp8x(0x10, sides)),
            (b"ALPH", &alpha),
            (b"VP8 ", &lossy),
        ]),
    ));
    let numbers = vec![1; 10_800 * 10_000];
    for interlaced in [false, true] {
        let frame = GifFrame {
            place: (0, 0),
            sides: (10_800, 10_000),
            numbers: &numbers,
            transparent: None,
            interlaced,
        };
        let name = if interlaced { ", interlaced" } else { "" };
        files.push((
            format!("gif, 108 MP{name}"),
            gif((10_800, 10_000), &[7; 6], &[frame]),
        ));
    }
    files
}

#[test]
#[ignore = "a measurement, in release, by hand"]
fn the_longest_time_between_two_looks() {
    for (name, file) in costly_files() {
        for side in [320, 4_096] {
            let (mut whole, mut between) = (Duration::MAX, Duration::MAX);
            let mut answer = None;
            for _ in 0..3 {
                let decoder = RustDecoder::with_limits(Limits {
                    clock: noting_clock,
                    ..Limits::SHIPPED
                });
                LAST.set(None);
                LONGEST.set(Duration::ZERO);
                let started = Instant::now();
                let ask = DecodeAsk::new(side, side);
                answer = Some(decoder.decode(&file, ask, &CancelToken::new()).err());
                noting_clock();
                whole = whole.min(started.elapsed());
                between = between.min(LONGEST.get());
            }
            let (whole, between) = (whole.as_millis(), between.as_millis());
            println!(
                "{name}, {} bytes, at {side} px: {whole} ms, {between} ms with no look, {answer:?}",
                file.len()
            );
        }
    }
}
