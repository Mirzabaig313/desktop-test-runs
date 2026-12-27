//! What a decode may spend: its memory, its scans and its time, and how it ends when it is
//! cancelled or a package panics.

use std::cell::{Cell, RefCell};
use std::io::{Read, Seek, SeekFrom};
use std::panic::resume_unwind;
use std::time::{Duration, Instant};

use framebind_core::image::{DecodeAsk, DecodedImage, ImageDecoder, ImageError};
use framebind_core::plugin::CancelToken;

use super::files::{
    GifFrame, Jpeg, Scans, WebPKind, empty_blocks_zlib, gif, ihdr, jpeg, lossless_with_groups,
    noise, png, png_of, put_deep_code, riff, webp, webp_chunk, zeros_zlib,
};
use super::refusals::whole_files;
use super::{decode, whole};
use crate::RustDecoder;
use crate::budget::{LARGE_WORK_BYTES, Limits, MAX_DECODE_MS, probe};
use crate::jpeg::MAX_JPEG_SCANS;
use crate::pieces::Pieces;

fn decode_within(work_bytes: u64, encoded: &[u8]) -> Result<DecodedImage, ImageError> {
    let limits = Limits {
        work_bytes,
        ..Limits::SHIPPED
    };
    RustDecoder::with_limits(limits).decode(encoded, whole(), &CancelToken::new())
}

#[test]
fn the_memory_estimate_refuses_past_the_limit() {
    for (name, file) in whole_files() {
        probe::take_reserved();
        decode(&file, whole()).expect("decodes");
        let needed = probe::take_reserved();
        assert!(decode_within(needed, &file).is_ok(), "{name}: just under");
        assert_eq!(
            decode_within(needed - 1, &file).err(),
            Some(ImageError::TooManyPixels),
            "{name}: just over"
        );
    }
}

#[test]
fn large_pictures_that_need_too_much_are_refused() {
    // Each within the caps of a source, and past 256 MiB in the way its format is decoded.
    let color = |_: usize, _: usize| [0; 3];
    let small = DecodeAsk::new(64, 64);
    // 5 bytes a pixel for the coefficients of a progressive file with halved colours, 12 for a file
    // with a scan for each component, 4 for an interlaced PNG.
    let progressive = jpeg((8_000, 6_000), Scans::Progressive, color);
    let apart = jpeg((6_000, 4_000), Scans::Apart, color);
    let interlaced = png_of(&[
        (b"IHDR", &ihdr((9_000, 9_000), 8, 6, true)),
        (b"IDAT", &zeros_zlib(1 << 20)),
    ]);
    for (name, file) in [
        ("progressive jpeg", progressive),
        ("jpeg in scans", apart),
        ("interlaced png", interlaced),
    ] {
        let refused = Some(ImageError::TooManyPixels);
        assert_eq!(decode(&file, small).err(), refused, "{name}");
    }
    // A file of the same sides that is decoded by rows needs little.
    let together = jpeg((8_000, 6_000), Scans::Together, color);
    probe::take_reserved();
    assert!(decode(&together, small).is_ok());
    let needed = probe::take_reserved();
    assert!(needed < 32 << 20, "{needed} bytes");
}

#[test]
fn a_png_past_its_size_stops_there() {
    // One row of pixels, and data that would unpack to 64 MB. The package reads no further than the
    // picture, as other decoders do, so the file is a picture with something behind it.
    let file = png_of(&[
        (b"IHDR", &ihdr((8, 1), 8, 0, false)),
        (b"IDAT", &zeros_zlib(64 << 20)),
    ]);
    probe::take_reserved();
    let image = decode(&file, whole()).expect("decodes");
    assert!(
        image
            .pixels()
            .chunks(4)
            .all(|pixel| pixel == [0, 0, 0, 255])
    );
    assert!(probe::take_reserved() < 8 << 20);
}

/// A progressive JPEG with this many scans: the means, then one more bit of them again and again.
fn jpeg_with_scans(scans: usize) -> Vec<u8> {
    let file = Jpeg {
        sides: (8, 8),
        components: &[(1, 1)],
        scans: Scans::Progressive,
        segments: &[],
    }
    .file(|_, _, _| 90);
    let starts: Vec<usize> = file
        .windows(2)
        .enumerate()
        .filter(|(_, kind)| *kind == [0xff, 0xda])
        .map(|(at, _)| at)
        .collect();
    // The scan of the rest may come again at full precision.
    let (rest, end) = (&file[starts[1]..file.len() - 2], &file[file.len() - 2..]);
    let mut many = file[..starts[1]].to_vec();
    for _ in 1..scans {
        many.extend(rest);
    }
    many.extend(end);
    many
}

#[test]
fn a_jpeg_with_too_many_scans_is_refused() {
    assert!(decode(&jpeg_with_scans(MAX_JPEG_SCANS), whole()).is_ok());
    assert_eq!(
        decode(&jpeg_with_scans(MAX_JPEG_SCANS + 1), whole()).err(),
        Some(ImageError::Malformed)
    );
}

#[test]
fn a_long_profile_is_dropped() {
    // A profile that converts, and the same one behind 64 KiB of padding: the second is ignored,
    // and the picture decodes.
    let mut long = super::color::display_p3();
    let read = decode(&jpeg_with_profile(&long), whole()).expect("decodes");
    long.resize(70_000, 0);
    let size = (long.len() as u32).to_be_bytes();
    long[..4].copy_from_slice(&size);
    let dropped = decode(&jpeg_with_profile(&long), whole()).expect("decodes");
    let plain = decode(&jpeg_with_profile(&[0; 9]), whole()).expect("decodes");
    assert_ne!(read.pixels(), plain.pixels());
    assert_eq!(dropped.pixels(), plain.pixels());
}

/// A flat JPEG with `profile` in as many segments as it takes.
fn jpeg_with_profile(profile: &[u8]) -> Vec<u8> {
    let parts: Vec<&[u8]> = profile.chunks(60_000).collect();
    let segments: Vec<Vec<u8>> = (1u8..)
        .zip(&parts)
        .map(|(number, part)| [&b"ICC_PROFILE\0"[..], &[number, parts.len() as u8], part].concat())
        .collect();
    let mut all = vec![super::files::ADOBE_PLAIN];
    all.extend(segments.iter().map(|segment| (0xe2, &segment[..])));
    Jpeg {
        sides: (8, 8),
        components: &[(1, 1); 3],
        scans: Scans::Together,
        segments: &all,
    }
    .file(|component, _, _| [200, 40, 90][component])
}

/// What the test's clock does at each look, on this thread.
#[derive(Clone, Copy)]
enum AtLook {
    Nothing,
    /// The time is up from this look on.
    TimeIsUp(u32),
    /// The token is cancelled at this look.
    Cancel(u32),
    /// The look panics, inside whatever asked.
    Panic(u32),
}

thread_local! {
    static AT_LOOK: Cell<AtLook> = const { Cell::new(AtLook::Nothing) };
    static LOOKS: Cell<u32> = const { Cell::new(0) };
    static TOKEN: RefCell<Option<CancelToken>> = const { RefCell::new(None) };
    static START: Instant = Instant::now();
}

/// The clock of these tests: it stands still but for what [`AT_LOOK`] says. Its first look is the
/// one that starts the decode.
fn scripted_clock() -> Instant {
    let look = LOOKS.replace(LOOKS.get() + 1);
    let start = START.with(|start| *start);
    match AT_LOOK.get() {
        AtLook::TimeIsUp(at) if look >= at => {
            return start + Duration::from_millis(MAX_DECODE_MS.into());
        }
        AtLook::Cancel(at) if look == at => {
            TOKEN.with_borrow(|token| token.as_ref().expect("set").cancel());
        }
        // A panic that the hook does not print, since there are hundreds of them.
        AtLook::Panic(at) if look == at => resume_unwind(Box::new("the test's clock")),
        _ => {}
    }
    start
}

/// A decoder under the scripted clock.
fn scripted_decoder() -> RustDecoder {
    RustDecoder::with_limits(Limits {
        clock: scripted_clock,
        ..Limits::SHIPPED
    })
}

/// Decodes under the scripted clock and answers how often it was looked at.
fn decode_scripted(encoded: &[u8], script: AtLook) -> (Result<(), ImageError>, u32) {
    decode_scripted_by(&scripted_decoder(), encoded, script)
}

fn decode_scripted_by(
    decoder: &RustDecoder,
    encoded: &[u8],
    script: AtLook,
) -> (Result<(), ImageError>, u32) {
    let token = CancelToken::new();
    AT_LOOK.set(script);
    LOOKS.set(0);
    TOKEN.set(Some(token.clone()));
    let answer = decoder.decode(encoded, DecodeAsk::new(30, 30), &token);
    (answer.map(|_| ()), LOOKS.get())
}

/// A WebP of one pixel whose tables take some 100 MB: a decode that has to have the turn of the
/// large ones, and that no count of pixels tells from a small one.
fn large_work() -> Vec<u8> {
    let data = lossless_with_groups((1, 1), 9_000, |bits| put_deep_code(bits, 10));
    riff(&[(b"VP8L", &data)])
}

#[test]
fn a_large_decode_waits_for_its_turn() {
    let file = large_work();
    let decoder = scripted_decoder();
    AT_LOOK.set(AtLook::Nothing);
    let first = decoder.budget(&CancelToken::new());
    assert_eq!(first.reserve(LARGE_WORK_BYTES + 1), Ok(()));
    // It waits, and looks at its time and its cancel meanwhile.
    for (script, end) in [
        (AtLook::TimeIsUp(40), ImageError::TooManyPixels),
        (AtLook::Cancel(40), ImageError::Cancelled),
    ] {
        probe::take_reserved();
        let (answer, looks) = decode_scripted_by(&decoder, &file, script);
        assert_eq!(answer, Err(end));
        assert!((40..44).contains(&looks), "{looks} looks");
        let held = probe::take_reserved();
        assert!(
            held <= LARGE_WORK_BYTES,
            "{held} bytes held beside the first"
        );
    }
    // A small decode does not wait.
    for (name, small) in whole_files() {
        let (answer, _) = decode_scripted_by(&decoder, &small, AtLook::Nothing);
        assert_eq!(answer, Ok(()), "{name}");
    }
    // The turn is free once the first ends, also when a decode that has it panics.
    drop(first);
    let (answer, all) = decode_scripted_by(&decoder, &file, AtLook::Nothing);
    assert_eq!(answer, Ok(()));
    let (answer, _) = decode_scripted_by(&decoder, &file, AtLook::Panic(all - 2));
    assert_eq!(answer, Err(ImageError::Malformed));
    let (answer, _) = decode_scripted_by(&decoder, &file, AtLook::Nothing);
    assert_eq!(answer, Ok(()));
}

#[test]
fn two_large_decodes_both_end() {
    let file = large_work();
    let decoder = RustDecoder::new();
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                let image = decoder.decode(&file, whole(), &CancelToken::new());
                assert!(image.is_ok());
            });
        }
    });
}

/// The looks to try: all of the first ones and the last ones, and some between.
fn looks(all: u32) -> impl Iterator<Item = u32> {
    (1..all).filter(move |look| *look < 60 || all - look < 40 || look % 17 == 0)
}

#[test]
fn a_decode_past_its_time_is_refused() {
    for (name, file) in whole_files() {
        let (whole, all) = decode_scripted(&file, AtLook::Nothing);
        assert_eq!(whole, Ok(()), "{name}");
        assert!(all > 20, "{name} looks {all} times");
        for look in looks(all) {
            let (answer, _) = decode_scripted(&file, AtLook::TimeIsUp(look));
            assert_eq!(
                answer,
                Err(ImageError::TooManyPixels),
                "{name} at {look} of {all}"
            );
        }
    }
}

#[test]
fn work_that_makes_no_pixel_is_looked_into() {
    // 2 MiB of blocks that hold nothing: the package would go through them in one call.
    let file = png_of(&[
        (b"IHDR", &ihdr((4, 4), 8, 6, false)),
        (b"IDAT", &empty_blocks_zlib(2 << 20)),
    ]);
    let (answer, looks) = decode_scripted(&file, AtLook::Nothing);
    assert_eq!(answer, Err(ImageError::Malformed));
    assert!(looks > 128, "{looks} looks");
    let (answer, looks) = decode_scripted(&file, AtLook::TimeIsUp(50));
    assert_eq!(answer, Err(ImageError::TooManyPixels));
    assert!(looks < 60, "{looks} looks");
}

/// Holds the decode of `file` to at least `least` looks, and to an end soon after the time is up in
/// the middle of them.
fn assert_looked_into(file: &[u8], least: u32) {
    let (answer, looks) = decode_scripted(file, AtLook::Nothing);
    assert_eq!(answer, Ok(()));
    assert!(looks >= least, "{looks} looks");
    let (answer, looks) = decode_scripted(file, AtLook::TimeIsUp(least / 2));
    assert_eq!(answer, Err(ImageError::TooManyPixels));
    assert!(looks <= least / 2 + 3, "{looks} looks");
}

#[test]
fn a_lossless_webp_is_looked_into() {
    // 12,000 pixels of noise in 4 rows: the looks at the rows alone are a few.
    let file = webp((3_000, 4), WebPKind::Lossless, &noise(3_000 * 4 * 4));
    assert_looked_into(&file, 40);
}

#[test]
fn an_interlaced_gif_is_looked_into() {
    // A look for each row as it is read, and one as it is drawn.
    let numbers: Vec<u8> = noise(40 * 400).iter().map(|level| level % 4).collect();
    let frame = GifFrame {
        place: (0, 0),
        sides: (40, 400),
        numbers: &numbers,
        transparent: None,
        interlaced: true,
    };
    assert_looked_into(&gif((40, 400), &[7; 12], &[frame]), 800);
}

#[test]
fn the_reader_looks_by_reads_bytes_and_seeks() {
    let decoder = RustDecoder::new();
    let token = CancelToken::new();
    let budget = decoder.budget(&token);
    token.cancel();
    let file = vec![0; 200_000];
    let pieces = [&file[..]];
    // One byte at a time: the 256th read ends it. By 16 KiB: the fifth.
    for (length, reads) in [(1, 255), (16 * 1024, 4)] {
        let mut reader = Pieces::new(&pieces, &budget);
        let mut out = vec![0; length];
        for _ in 0..reads {
            assert!(reader.read(&mut out).is_ok());
        }
        assert!(reader.read(&mut out).is_err(), "{length} bytes a read");
    }
    assert!(
        Pieces::new(&pieces, &budget)
            .seek(SeekFrom::Start(9))
            .is_err()
    );
}

/// A lossy WebP of `sides` whose data is made `bytes` long.
fn padded_lossy(sides: (u16, u16), bytes: usize) -> Vec<u8> {
    let small = webp((16, 16), WebPKind::Lossy, &noise(16 * 16 * 3));
    let mut data = webp_chunk(&small, b"VP8 ");
    data[6..8].copy_from_slice(&sides.0.to_le_bytes());
    data[8..10].copy_from_slice(&sides.1.to_le_bytes());
    data.resize(bytes, 0);
    riff(&[(b"VP8 ", &data)])
}

#[test]
fn a_lossy_webp_of_long_work_is_refused() {
    // Nothing can stop the package once it has the data, so what it may have is limited: many
    // bytes, many pixels, and less of each when both are there.
    let refused = Some(ImageError::TooManyPixels);
    for (sides, bytes) in [
        ((16, 16), 12_000_000),
        ((6_400, 6_400), 1_000),
        ((4_800, 4_800), 5_000_000),
    ] {
        let file = padded_lossy(sides, bytes);
        probe::take_reserved();
        assert_eq!(decode(&file, whole()).err(), refused, "{sides:?}, {bytes}");
        assert_eq!(probe::take_reserved(), 0, "refused before it is planned");
    }
    assert!(decode(&padded_lossy((16, 16), 9_000_000), whole()).is_ok());
}

#[test]
fn a_cancelled_token_stops_each_format() {
    for (name, file) in whole_files() {
        let cancelled = CancelToken::new();
        cancelled.cancel();
        let decoder = RustDecoder::new();
        let refused = Some(ImageError::Cancelled);
        assert_eq!(decoder.header(&file, &cancelled).err(), refused, "{name}");
        assert_eq!(decoder.decode(&file, whole(), &cancelled).err(), refused);
        let (_, all) = decode_scripted(&file, AtLook::Nothing);
        for look in looks(all) {
            // The look that cancels has read the token already; the next one ends the decode.
            let (answer, looked) = decode_scripted(&file, AtLook::Cancel(look));
            if look + 1 < all {
                assert_eq!(
                    answer,
                    Err(ImageError::Cancelled),
                    "{name} at {look} of {all}"
                );
                assert!(
                    looked < all || all - look < 4,
                    "{name} went on to {looked} of {all}"
                );
            }
        }
    }
}

#[test]
fn a_panicking_package_is_malformed() {
    // The clock panics where the package asks it, with the package's own frames below it.
    for (name, file) in whole_files() {
        let (_, all) = decode_scripted(&file, AtLook::Nothing);
        for look in looks(all) {
            let (answer, _) = decode_scripted(&file, AtLook::Panic(look));
            assert_eq!(
                answer,
                Err(ImageError::Malformed),
                "{name} at {look} of {all}"
            );
        }
        // Nothing stays from it: the next decode is whole.
        assert_eq!(decode_scripted(&file, AtLook::Nothing), (Ok(()), all));
    }
}

#[test]
fn one_decoder_serves_two_threads() {
    let decoder = RustDecoder::new();
    let file = png((64, 64), 4, &noise(64 * 64 * 4));
    let expected = decode(&file, whole()).expect("decodes");
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                let image = decoder.decode(&file, whole(), &CancelToken::new());
                assert_eq!(image.expect("decodes").pixels(), expected.pixels());
            });
        }
    });
}
