//! What a lossless WebP's code tables take, counted from its data before the package reads it. That
//! the count covers what the heap then holds is measured in `tests/memory/`.

use framebind_core::image::{DecodeAsk, ImageError};
use framebind_core::plugin::CancelToken;

use super::files::{
    RandomLossless, WebPKind, lossless_head, lossless_with_a_doubled_symbol, lossless_with_groups,
    lossless_with_groups_in_doubt, noise, put_deep_code, put_single_code, riff, vp8x, webp,
    webp_chunk,
};
use super::{decode, whole};
use crate::RustDecoder;
use crate::webp::tables::{TableReader, TwoSymbols, package_bytes};

/// The bytes counted for lossless data of `sides`, its head included.
fn counted(sides: (u32, u32), data: &[u8]) -> Result<u64, ImageError> {
    let decoder = RustDecoder::new();
    let budget = decoder.budget(&CancelToken::new());
    package_bytes(&data[5..], sides, 0, &budget)
}

#[test]
fn random_pictures_are_read_as_the_package_reads() {
    // The groups that a file names are the package's own answer, and depend on every bit of the
    // small pictures before them: their codes, the runs copied in them, their colour caches and the
    // picture's width behind a palette. A reading that strays from the package's counts something
    // else.
    let decoder = RustDecoder::new();
    let (mut copies, mut packed) = (0, 0);
    for seed in 1..=100 {
        let picture = RandomLossless::new(seed);
        copies += picture.copies;
        packed += u32::from(picture.is_packed);
        let data = &picture.data[5..];
        let budget = decoder.budget(&CancelToken::new());
        let counted =
            TableReader::new(data, TwoSymbols::AsWritten, 0, &budget).count(picture.sides);
        assert_eq!(counted, Ok(picture.kept_bytes), "seed {seed}");
        let image = decode(&riff(&[(b"VP8L", &picture.data)]), DecodeAsk::new(8, 8));
        assert!(image.is_ok(), "seed {seed}");
    }
    assert!(
        copies > 500 && packed > 15,
        "{copies} runs, {packed} packed"
    );
}

#[test]
fn the_packages_own_files_are_counted() {
    // Its writer uses a predictor and one group of codes; each of the five has a table of at most
    // 1,024 entries of 2 bytes and a second one.
    for sides in [(1, 1), (5, 3), (64, 64), (200, 131)] {
        let data = noise(sides.0 as usize * sides.1 as usize * 4);
        let file = webp(sides, WebPKind::Lossless, &data);
        let bytes = counted(sides, &webp_chunk(&file, b"VP8L")).expect("reads");
        assert!((800..200_000).contains(&bytes), "{sides:?}: {bytes}");
    }
}

#[test]
fn every_group_is_counted() {
    let sides = (1_000, 700);
    for groups in [1, 2, 700] {
        let data = lossless_with_groups(sides, groups, |bits| put_deep_code(bits, 10));
        let bytes = counted(sides, &data).expect("reads");
        // Five tables of 1,024 entries for each group but the last, which has none, and the list.
        let least = u64::from(groups - 1) * 5 * 2_048;
        let most = least + u64::from(groups) * 1_000 + 100;
        assert!((least..=most).contains(&bytes), "{groups} groups: {bytes}");
        let image = decode(&riff(&[(b"VP8L", &data)]), DecodeAsk::new(8, 8)).expect("decodes");
        assert_eq!(image.pixels()[..4], [10, 20, 30, 255]);
    }
}

#[test]
fn too_many_groups_are_refused() {
    // A picture of one pixel that names 65,536 groups: 5 MB of codes that would take 650 MB.
    let data = lossless_with_groups((1, 1), 65_536, |bits| put_deep_code(bits, 10));
    assert!(data.len() < 6 << 20, "{} bytes", data.len());
    let file = riff(&[(b"VP8L", &data)]);
    assert_eq!(
        decode(&file, whole()).err(),
        Some(ImageError::TooManyPixels)
    );
    // The same data as the alpha of a lossy picture, where its head is left out.
    let lossy = webp_chunk(&webp((1, 1), WebPKind::Lossy, &[9; 3]), b"VP8 ");
    let mut alpha = vec![1];
    alpha.extend(&data[5..]);
    let file = riff(&[
        (b"VP8X", &vp8x(0x10, (1, 1))),
        (b"ALPH", &alpha),
        (b"VP8 ", &lossy),
    ]);
    assert_eq!(
        decode(&file, whole()).err(),
        Some(ImageError::TooManyPixels)
    );
}

#[test]
fn tables_in_doubt_are_counted() {
    // How many groups there are depends on how the package reads a code of two symbols, which its
    // 0.2.5 does in a way of its own. The larger number counts, so another version holds it too.
    for (name, data) in [
        ("the larger first", lossless_with_groups_in_doubt()),
        ("one symbol twice", lossless_with_a_doubled_symbol()),
    ] {
        assert!(data.len() < 6 << 20, "{name}: {} bytes", data.len());
        let file = riff(&[(b"VP8L", &data)]);
        let refused = Some(ImageError::TooManyPixels);
        assert_eq!(decode(&file, whole()).err(), refused, "{name}");
    }
}

#[test]
fn long_codes_are_counted_with_their_second_table() {
    let sides = (16, 16);
    let short = lossless_with_groups(sides, 2, |bits| put_deep_code(bits, 10));
    let long = lossless_with_groups(sides, 2, |bits| put_deep_code(bits, 15));
    let (short, long) = (counted(sides, &short), counted(sides, &long));
    // The one string of ten bits that starts longer codes has a table of 32 entries.
    let more = long.expect("reads") - short.expect("reads");
    assert!((5 * 64..=5 * 400).contains(&more), "{more}");
}

#[test]
fn data_that_ends_early_is_malformed() {
    let sides = (64, 64);
    let file = webp(sides, WebPKind::Lossless, &noise(64 * 64 * 4));
    let data = webp_chunk(&file, b"VP8L");
    let whole = counted(sides, &data).expect("reads");
    // The tables come first, so data cut behind them is still counted.
    let refused = (5..data.len())
        .step_by(7)
        .filter(|&cut| counted(sides, &data[..cut]) != Ok(whole))
        .inspect(|&cut| {
            assert_eq!(
                counted(sides, &data[..cut]),
                Err(ImageError::Malformed),
                "{cut}"
            );
        })
        .count();
    assert!(refused > 10, "{refused}");
}

#[test]
fn a_transform_named_twice_is_malformed() {
    let mut bits = lossless_head((8, 8), false);
    for _ in 0..2 {
        // A transform follows, and it is the green one, which has no data.
        bits.put(1, 1);
        bits.put(2, 2);
    }
    bits.put(0, 32);
    assert_eq!(counted((8, 8), &bits.bytes), Err(ImageError::Malformed));
}

#[test]
fn a_code_that_leaves_bits_unused_is_malformed() {
    let mut bits = lossless_head((8, 8), false);
    // No transform, no cache, one group; a code for lengths with one length of 1 bit and one of 2.
    bits.put(0, 3);
    bits.put(0, 1);
    bits.put(0, 4);
    for length in [1, 2, 0, 0] {
        bits.put(length, 3);
    }
    bits.put(0, 64 - 32);
    assert_eq!(counted((8, 8), &bits.bytes), Err(ImageError::Malformed));
}

#[test]
fn a_wrong_cache_size_is_malformed() {
    for size in [0, 12, 15] {
        let mut bits = lossless_head((8, 8), false);
        bits.put(0, 1);
        bits.put(1, 1);
        bits.put(size, 4);
        for symbol in 0..5 {
            put_single_code(&mut bits, symbol);
        }
        bits.put(0, 32);
        assert_eq!(counted((8, 8), &bits.bytes), Err(ImageError::Malformed));
    }
}

#[test]
fn a_distance_before_the_picture_is_malformed() {
    // A palette of two colours, whose first pixel is a copy of one before it.
    let mut bits = lossless_head((8, 8), false);
    bits.put(1, 1);
    bits.put(3, 2);
    bits.put(1, 8);
    bits.put(0, 1);
    // Green: one symbol, a length. It is past 255, so the code is written in full: a run of zeros
    // to 256, then a length of 1.
    bits.put(0, 1);
    bits.put(4, 4);
    for place in 0..8 {
        // The order starts with 17, 18, 0, 1: 18 and 1 have one bit each.
        bits.put(u32::from(place == 1 || place == 3), 3);
    }
    bits.put(0, 1);
    // 138 zeros, 118 zeros, a 1, and 23 zeros. The code of 1 is the bit 0, that of 18 the bit 1.
    for (code, extra) in [(1, Some(127)), (1, Some(107)), (0, None), (1, Some(12))] {
        bits.put(code, 1);
        if let Some(extra) = extra {
            bits.put(extra, 7);
        }
    }
    for symbol in 0..4 {
        put_single_code(&mut bits, symbol);
    }
    bits.put(0, 32);
    // Only the package looks where a run comes from: it changes no count.
    let file = riff(&[(b"VP8L", &bits.bytes)]);
    assert_eq!(decode(&file, whole()).err(), Some(ImageError::Malformed));
}
