//! What a decode holds on the heap, against what it said it would hold. An allocator that keeps the
//! largest sum of live blocks is this program's own, so the crate's sources are compiled into it a
//! second time, by their paths: the number a decode reserves is no public one.
//!
//! The estimate is meant as an upper bound. These tests hold it to every kind of file the decoder
//! reads, at sizes where the parts that grow with a picture outweigh the fixed ones, and the fuzz
//! target `image_decode` holds it to every file it makes.

// The crate's own modules, which name each other as `crate::<module>`.
#[path = "../../src/budget.rs"]
mod budget;
#[path = "../../src/canvas.rs"]
mod canvas;
#[path = "../../src/color.rs"]
mod color;
#[path = "../../src/decoder.rs"]
mod decoder;
#[path = "../../src/tests/files.rs"]
#[expect(dead_code, reason = "the unit tests use the rest")]
mod files;
#[path = "../../src/gif.rs"]
mod gif;
mod heap;
#[path = "../../src/jpeg.rs"]
mod jpeg;
#[path = "../../src/orientation.rs"]
mod orientation;
#[path = "../../src/pieces.rs"]
mod pieces;
#[path = "../../src/png.rs"]
mod png;
#[path = "../../src/webp/mod.rs"]
mod webp;

use std::sync::LazyLock;

use framebind_core::image::{DecodeAsk, DecodedImage, ImageDecoder, ImageError};
use framebind_core::plugin::CancelToken;

use budget::{Limits, probe};
use decoder::RustDecoder;
use files::{GifFrame, Scans, WebPKind};
use heap::{live, peak_of};

fn decode(encoded: &[u8], ask: DecodeAsk) -> Result<DecodedImage, ImageError> {
    RustDecoder::new().decode(encoded, ask, &CancelToken::new())
}

const WHOLE: DecodeAsk = DecodeAsk::new(4_096, 4_096);
const THUMBNAIL: DecodeAsk = DecodeAsk::new(320, 320);

/// A palette GIF of noise.
fn gif_file(sides: (u16, u16), interlaced: bool) -> Vec<u8> {
    let numbers: Vec<u8> = files::noise(usize::from(sides.0) * usize::from(sides.1))
        .iter()
        .map(|level| level % 4)
        .collect();
    let frame = GifFrame {
        place: (0, 0),
        sides,
        numbers: &numbers,
        transparent: None,
        interlaced,
    };
    files::gif(sides, &[7; 12], &[frame])
}

/// A file of every kind, with a million pixels or more, made once for the tests that read them.
static LARGE_FILES: LazyLock<Vec<(&'static str, Vec<u8>)>> = LazyLock::new(large_files);

fn large_files() -> Vec<(&'static str, Vec<u8>)> {
    let (width, height) = (1_400, 1_000);
    let sides = (width as u32, height as u32);
    let rgba = files::noise(width * height * 4);
    let rgb = files::noise(width * height * 3);
    let deep = files::ihdr(sides, 16, 6, false);
    let wide_rows = files::unfiltered(&files::noise(width * height * 8), width * 8);
    let interlaced = files::ihdr(sides, 8, 6, true);
    let passes = files::interlaced_rows(sides, 4, &rgba);
    let color = |x: usize, y: usize| [x as u8, y as u8, (x ^ y) as u8];
    let jpeg_sides = (3_000, 2_000);
    let halved = |scans| {
        files::Jpeg {
            sides: jpeg_sides,
            components: &[(2, 2), (1, 1), (1, 1)],
            scans,
            segments: &[],
        }
        .file(|component, x, y| (component * 50 + x + y) as u8)
    };
    // Rows as long as a source may have them, sampled as few files are.
    let wide = |components: &[(u8, u8)], scans| {
        files::Jpeg {
            sides: (32_768, 40),
            components,
            scans,
            segments: &[files::ADOBE_PLAIN],
        }
        .file(|component, x, _| (component * 50 + x) as u8)
    };
    let frame_data = files::webp_chunk(&files::webp(sides, WebPKind::Lossless, &rgba), b"VP8L");
    let frame = files::anmf((0, 0), sides, &[(b"VP8L", &frame_data)]);
    let groups = files::lossless_with_groups(sides, 9_000, |bits| files::put_deep_code(bits, 15));
    vec![
        ("png", files::png(sides, 4, &rgba)),
        (
            "png of 16 bits",
            files::png_of(&[(b"IHDR", &deep), (b"IDAT", &files::stored_zlib(&wide_rows))]),
        ),
        (
            "interlaced png",
            files::png_of(&[
                (b"IHDR", &interlaced),
                (b"IDAT", &files::stored_zlib(&passes)),
            ]),
        ),
        (
            "png of the widest row",
            files::png((32_768, 40), 4, &files::noise(32_768 * 160)),
        ),
        ("jpeg", files::jpeg(jpeg_sides, Scans::Together, color)),
        (
            "jpeg in scans",
            files::jpeg(jpeg_sides, Scans::Apart, color),
        ),
        (
            "progressive jpeg",
            files::jpeg(jpeg_sides, Scans::Progressive, color),
        ),
        ("halved jpeg", halved(Scans::Together)),
        ("halved jpeg in scans", halved(Scans::Apart)),
        ("halved progressive jpeg", halved(Scans::Progressive)),
        (
            "wide jpeg in scans",
            wide(&[(4, 4), (1, 1), (2, 1), (1, 2)], Scans::Apart),
        ),
        (
            "wide progressive jpeg",
            wide(&[(4, 2), (1, 1), (1, 1)], Scans::Progressive),
        ),
        (
            "wide jpeg",
            wide(&[(2, 2), (1, 1), (1, 1)], Scans::Together),
        ),
        (
            "lossless webp",
            files::webp(sides, WebPKind::Lossless, &rgb),
        ),
        (
            "lossless webp, alpha",
            files::webp(sides, WebPKind::Lossless, &rgba),
        ),
        (
            "lossless webp, many tables",
            files::riff(&[(b"VP8L", &groups)]),
        ),
        ("lossy webp", files::webp(sides, WebPKind::Lossy, &rgb)),
        (
            "lossy webp, alpha",
            files::webp(sides, WebPKind::Lossy, &rgba),
        ),
        (
            "animated webp",
            files::riff(&[
                (b"VP8X", &files::vp8x(0x12, (3_000, 2_000))),
                (b"ANMF", &frame),
            ]),
        ),
        ("gif", gif_file((1_400, 1_000), false)),
        ("interlaced gif", gif_file((1_400, 1_000), true)),
    ]
}

/// The estimate may be larger than the peak by this many times, and by the parts it always adds.
const MOST_OVER: u64 = 3;

#[test]
fn the_estimate_covers_the_measured_peak() {
    let fixed = budget::FIXED_WORK_BYTES + 20 * (1 << 20);
    for (name, file) in LARGE_FILES.iter() {
        for ask in [WHOLE, THUMBNAIL] {
            probe::take_reserved();
            let (image, peak) = peak_of(|| decode(file, ask));
            let estimate = probe::take_reserved();
            image.unwrap_or_else(|error| panic!("{name}: {error:?}"));
            println!(
                "{name} at {} px: peak {peak}, estimate {estimate}",
                ask.max_width_px()
            );
            assert!(peak <= estimate, "{name}: {peak} held, {estimate} reserved");
            assert!(
                estimate <= peak * MOST_OVER + fixed,
                "{name}: {estimate} reserved for {peak}"
            );
        }
    }
}

#[test]
fn random_lossless_pictures_stay_within_the_estimate() {
    for seed in 1..=100 {
        let file = files::riff(&[(b"VP8L", &files::RandomLossless::new(seed).data)]);
        probe::take_reserved();
        let (image, peak) = peak_of(|| decode(&file, WHOLE));
        let estimate = probe::take_reserved();
        assert!(image.is_ok(), "seed {seed}");
        assert!(
            peak <= estimate,
            "seed {seed}: {peak} held, {estimate} reserved"
        );
    }
}

#[test]
fn a_refused_decode_makes_no_buffers() {
    // Held to a limit that no decode fits, each ends before it makes a buffer for the picture.
    let limits = Limits {
        work_bytes: budget::FIXED_WORK_BYTES,
        ..Limits::SHIPPED
    };
    let decoder = RustDecoder::with_limits(limits);
    let refused = Some(ImageError::TooManyPixels);
    for (name, file) in LARGE_FILES.iter() {
        let (answer, peak) = peak_of(|| decoder.decode(file, WHOLE, &CancelToken::new()));
        assert_eq!(answer.err(), refused, "{name}");
        assert!(peak < 1 << 20, "{name}: {peak} held");
    }
    // And files that pass the shipped limit.
    let color = |_: usize, _: usize| [0; 3];
    let interlaced = files::ihdr((9_000, 9_000), 8, 6, true);
    let groups = files::lossless_with_groups((1, 1), 65_536, |bits| files::put_deep_code(bits, 10));
    for (name, file) in [
        (
            "progressive jpeg",
            files::jpeg((8_000, 6_000), Scans::Progressive, color),
        ),
        (
            "interlaced png",
            files::png_of(&[(b"IHDR", &interlaced), (b"IDAT", &files::zeros_zlib(9_999))]),
        ),
        ("webp of many tables", files::riff(&[(b"VP8L", &groups)])),
    ] {
        let (answer, peak) = peak_of(|| decode(&file, THUMBNAIL));
        assert_eq!(answer.err(), refused, "{name}");
        assert!(peak < 1 << 20, "{name}: {peak} held");
    }
}

#[test]
fn inner_sides_make_no_buffers() {
    // A still picture and a frame of 16 by 16 whose data says 16,383 by 16,383: 400 MB of planes.
    let small = files::webp((16, 16), WebPKind::Lossy, &files::noise(768));
    let mut data = files::webp_chunk(&small, b"VP8 ");
    data[6..10].copy_from_slice(&[0xff, 0x3f, 0xff, 0x3f]);
    // Beside an alpha channel the package takes the container's word for the sides.
    let alpha = [0; 257];
    let chunks: [(&[u8; 4], &[u8]); 2] = [(b"ALPH", &alpha), (b"VP8 ", &data)];
    let frame = files::anmf((0, 0), (16, 16), &chunks);
    let head = files::vp8x(0x10, (16, 16));
    for file in [
        files::riff(&[(b"VP8X", &head), (b"VP8 ", &data)]),
        files::riff(&[(b"VP8X", &head), chunks[0], chunks[1]]),
        files::riff(&[(b"VP8X", &files::vp8x(2, (16, 16))), (b"ANMF", &frame)]),
    ] {
        let (answer, peak) = peak_of(|| decode(&file, WHOLE));
        assert_eq!(answer.err(), Some(ImageError::Malformed));
        assert!(peak < 1 << 20, "{peak} held");
    }
}

#[test]
fn a_files_notes_are_held_to_a_cap() {
    // 12 MB of profile, of extended XMP and of other notes in a JPEG of 8 by 8, and text in a PNG.
    let profile = [&b"ICC_PROFILE\0\x01\xff"[..], &[7; 60_000]].concat();
    let long_text = [
        &b"http://ns.adobe.com/xmp/extension/\0"[..],
        &[b'0'; 32],
        &[0, 0xff, 0, 0, 0, 0, 0, 0],
        &[7; 60_000],
    ]
    .concat();
    let mut segments = Vec::new();
    for _ in 0..100 {
        segments.push((0xe2, &profile[..]));
        segments.push((0xe1, &long_text[..]));
        segments.push((0xed, &profile[..]));
    }
    let jpeg = files::Jpeg {
        sides: (8, 8),
        components: &[(1, 1)],
        scans: Scans::Together,
        segments: &segments,
    }
    .file(|_, _, _| 9);
    let header = files::ihdr((2, 1), 8, 0, false);
    let text = [&b"Comment\0\0"[..], &files::zeros_zlib(16 << 20)].concat();
    let rows = files::stored_zlib(&[0, 1, 2]);
    let mut chunks: Vec<(&[u8; 4], &[u8])> = vec![(b"IHDR", &header)];
    chunks.extend([(b"zTXt", &text[..]); 40]);
    chunks.push((b"IDAT", &rows));
    let png = files::png_of(&chunks);
    for (name, file) in [("jpeg", jpeg), ("png", png)] {
        probe::take_reserved();
        let (image, peak) = peak_of(|| decode(&file, WHOLE));
        assert!(image.is_ok(), "{name}");
        let estimate = probe::take_reserved();
        assert!(peak <= estimate, "{name}: {peak} held, {estimate} reserved");
        assert!(peak < 2 << 20, "{name}: {peak} held");
    }
}

#[test]
fn a_claimed_partition_is_counted() {
    // A lossy WebP of some 60 bytes that claims a part of 14 MB: the package makes that buffer
    // before it looks for the data.
    let claimed = 14 << 20;
    let data = files::lossy_with_claim(claimed);
    let file = files::riff(&[(b"VP8 ", &data)]);
    probe::take_reserved();
    let (answer, peak) = peak_of(|| decode(&file, WHOLE));
    assert_eq!(answer.err(), Some(ImageError::Malformed));
    let estimate = probe::take_reserved();
    assert!(peak > claimed.into(), "the package makes it: {peak} held");
    assert!(peak <= estimate, "{peak} held, {estimate} reserved");
}

#[test]
fn a_thousand_decodes_leave_the_heap_flat() {
    let rgba = files::noise(24 * 24 * 4);
    let color = |x: usize, y: usize| [x as u8, y as u8, 3];
    let whole = [
        files::png((24, 24), 4, &rgba),
        files::jpeg((24, 24), Scans::Progressive, color),
        files::webp((24, 24), WebPKind::Lossless, &rgba),
        files::webp((24, 24), WebPKind::Lossy, &rgba),
        gif_file((24, 24), true),
    ];
    let decode_each = || {
        for file in &whole {
            decode(file, THUMBNAIL).expect("decodes");
            // A damaged one too: its way out is another.
            let mut damaged = file.clone();
            let middle = damaged.len() / 2;
            damaged[middle] ^= 0x5a;
            let _ = decode(&damaged, THUMBNAIL);
        }
    };
    // What is made once for the thread or the program is made here.
    decode_each();
    let before = live();
    for _ in 0..100 {
        decode_each();
    }
    assert_eq!(live(), before);
}
