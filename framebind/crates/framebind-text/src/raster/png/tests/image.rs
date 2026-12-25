//! Colour types, bit depths, row filters and the image's bounds.

use super::encode::{self, Deflate, Spec};
use super::{chunks_of, decoded, grey_rgba, pattern_rgba, png_of, spec};
use crate::raster::png::{
    MAX_STRIKE_DECODE_BYTES, MAX_STRIKE_PNG_BYTES, MAX_STRIKE_SIDE_PX, PngError, decode,
};

#[test]
fn rgba_decodes_with_every_filter_and_block() {
    let (w, h) = (13, 11);
    let rgba = pattern_rgba(w, h);
    for deflate in [Deflate::Stored, Deflate::Fixed, Deflate::Dynamic] {
        for filters in [&[0u8][..], &[1], &[2], &[3], &[4], &[4, 3, 2, 1, 0]] {
            let png = encode::png(&Spec {
                filters,
                deflate,
                ..spec(w, h, 6, 8, &rgba)
            });
            assert_eq!(
                decoded(&png, w, h).as_deref(),
                Ok(&rgba[..]),
                "{deflate:?}, filters {filters:?}"
            );
        }
    }
}

#[test]
fn grey_and_rgb_expand_to_opaque_rgba() {
    let grey = [0u8, 9, 128, 255, 77, 1];
    let png = encode::png(&Spec {
        filters: &[1, 4],
        ..spec(3, 2, 0, 8, &grey)
    });
    let want: Vec<u8> = grey.iter().flat_map(|&g| [g, g, g, 255]).collect();
    assert_eq!(decoded(&png, 3, 2), Ok(want));

    let rgb = [1u8, 2, 3, 200, 100, 50];
    let png = encode::png(&spec(2, 1, 2, 8, &rgb));
    assert_eq!(
        decoded(&png, 2, 1),
        Ok(vec![1, 2, 3, 255, 200, 100, 50, 255])
    );
}

#[test]
fn grey_alpha_keeps_its_alpha() {
    let ga = [10u8, 0, 20, 128, 30, 255];
    let png = encode::png(&Spec {
        filters: &[3],
        ..spec(3, 1, 4, 8, &ga)
    });
    let want = vec![10, 10, 10, 0, 20, 20, 20, 128, 30, 30, 30, 255];
    assert_eq!(decoded(&png, 3, 1), Ok(want));
}

/// The colour key of a grey or RGB image is not read, as swash did not read it.
#[test]
fn grey_and_rgb_color_keys_are_ignored() {
    let rgb = [1u8, 2, 3];
    let png = encode::png(&Spec {
        trns: &[0, 1, 0, 2, 0, 3],
        ..spec(1, 1, 2, 8, &rgb)
    });
    assert_eq!(decoded(&png, 1, 1), Ok(vec![1, 2, 3, 255]));
    let png = encode::png(&Spec {
        trns: &[0, 9],
        ..spec(1, 1, 0, 8, &[9])
    });
    assert_eq!(decoded(&png, 1, 1), Ok(vec![9, 9, 9, 255]));
}

const PALETTE: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [9, 8, 7]];

#[test]
fn palettes_take_alpha_from_their_transparency() {
    let indices = [0u8, 1, 2, 3, 3, 0];
    let png = encode::png(&Spec {
        palette: &PALETTE,
        trns: &[0, 128],
        filters: &[2],
        deflate: Deflate::Dynamic,
        ..spec(3, 2, 3, 8, &indices)
    });
    let want: Vec<u8> = [0usize, 1, 2, 3, 3, 0]
        .iter()
        .flat_map(|&i| {
            let [r, g, b] = PALETTE[i];
            [r, g, b, [0, 128, 255, 255][i]]
        })
        .collect();
    assert_eq!(decoded(&png, 3, 2), Ok(want));
}

/// Noto Color Emoji stores some flags as palettes of 4 bits; 1 and 2 bits unpack the same way,
/// the first pixel in the high bits.
#[test]
fn small_palette_indices_unpack_high_bits_first() {
    let want: Vec<u8> = [3usize, 0, 1, 2, 2]
        .iter()
        .flat_map(|&i| {
            let [r, g, b] = PALETTE[i];
            [r, g, b, 255]
        })
        .collect();
    // Five pixels of 1, 2 and 4 bits; the padding bits of each row are not read.
    for (depth, rows) in [(2u8, [0b1100_0110, 0b1001_1111]), (4, [0x30, 0x12])] {
        let mut rows = rows.to_vec();
        if depth == 4 {
            rows.push(0x2F);
        }
        let png = encode::png(&Spec {
            palette: &PALETTE,
            ..spec(5, 1, 3, depth, &rows)
        });
        assert_eq!(
            decoded(&png, 5, 1).as_deref(),
            Ok(&want[..]),
            "{depth} bits"
        );
    }
    let png = encode::png(&Spec {
        palette: &PALETTE[..2],
        ..spec(5, 1, 3, 1, &[0b1011_0111])
    });
    let pick = |i: usize| {
        let [r, g, b] = PALETTE[i];
        [r, g, b, 255]
    };
    let want: Vec<u8> = [1, 0, 1, 1, 0].into_iter().flat_map(pick).collect();
    assert_eq!(decoded(&png, 5, 1), Ok(want));
}

#[test]
fn an_index_past_the_palette_is_refused() {
    let png = encode::png(&Spec {
        palette: &PALETTE[..2],
        ..spec(2, 1, 3, 8, &[1, 2])
    });
    assert_eq!(decoded(&png, 2, 1), Err(PngError::Palette));
}

#[test]
fn palette_chunks_are_checked() {
    let indexed = |palette: &[[u8; 3]], trns: &[u8], depth: u8| {
        encode::png(&Spec {
            palette,
            trns,
            ..spec(1, 1, 3, depth, &[0])
        })
    };
    // No palette, a transparency longer than the palette, more entries than the bit depth
    // indexes.
    assert_eq!(decoded(&indexed(&[], &[], 8), 1, 1), Err(PngError::Palette));
    let trns = [0u8; 5];
    assert_eq!(
        decoded(&indexed(&PALETTE, &trns, 8), 1, 1),
        Err(PngError::Palette)
    );
    assert_eq!(
        decoded(&indexed(&PALETTE, &[], 1), 1, 1),
        Err(PngError::Palette)
    );
    // 256 entries is the most a palette holds.
    let full = [[1, 2, 3]; 256];
    assert_eq!(
        decoded(&indexed(&full, &[], 8), 1, 1),
        Ok(vec![1, 2, 3, 255])
    );
    let mut chunks = chunks_of(&indexed(&full, &[], 8));
    chunks[1].1.extend([4, 5, 6]);
    assert_eq!(decoded(&png_of(&chunks), 1, 1), Err(PngError::Palette));
    // A palette whose length is not a multiple of 3.
    let mut chunks = chunks_of(&indexed(&PALETTE, &[], 8));
    chunks[1].1.pop();
    assert_eq!(decoded(&png_of(&chunks), 1, 1), Err(PngError::Palette));
}

/// 16-bit samples, grey under 8 bits and interlacing: no target font uses them (Apple Color
/// Emoji and Noto Color Emoji were read), so they are refused.
#[test]
fn unused_formats_are_refused() {
    let png = encode::png(&spec(1, 1, 6, 16, &[0; 8]));
    assert_eq!(decoded(&png, 1, 1), Err(PngError::Unsupported));
    let png = encode::png(&spec(1, 1, 0, 16, &[0; 2]));
    assert_eq!(decoded(&png, 1, 1), Err(PngError::Unsupported));
    for depth in [1u8, 2, 4] {
        let png = encode::png(&spec(1, 1, 0, depth, &[0]));
        assert_eq!(decoded(&png, 1, 1), Err(PngError::Unsupported), "{depth}");
    }
    let mut chunks = chunks_of(&encode::png(&spec(1, 1, 0, 8, &[0])));
    chunks[0].1 = encode::ihdr(1, 1, 8, 0, 1);
    assert_eq!(decoded(&png_of(&chunks), 1, 1), Err(PngError::Unsupported));
}

#[test]
fn bad_header_fields_are_refused() {
    let base = chunks_of(&encode::png(&spec(1, 1, 0, 8, &[0])));
    let with = |ihdr: Vec<u8>| {
        let mut chunks = base.clone();
        chunks[0].1 = ihdr;
        png_of(&chunks)
    };
    let mut cases = vec![
        // A colour type that does not exist, and depths a colour type does not have.
        encode::ihdr(1, 1, 8, 1, 0),
        encode::ihdr(1, 1, 4, 2, 0),
        encode::ihdr(1, 1, 3, 3, 0),
        encode::ihdr(1, 1, 16, 3, 0),
        encode::ihdr(1, 1, 7, 6, 0),
        // An interlace method that does not exist.
        encode::ihdr(1, 1, 8, 0, 2),
    ];
    // Compression and filter methods other than 0.
    for at in [10, 11] {
        let mut ihdr = encode::ihdr(1, 1, 8, 0, 0);
        ihdr[at] = 1;
        cases.push(ihdr);
    }
    let mut long = encode::ihdr(1, 1, 8, 0, 0);
    long.push(0);
    cases.push(long);
    for ihdr in cases {
        assert_eq!(
            decoded(&with(ihdr.clone()), 1, 1),
            Err(PngError::Header),
            "{ihdr:?}"
        );
    }
    assert_eq!(
        decoded(&with(encode::ihdr(0, 1, 8, 0, 0)), 0, 1),
        Err(PngError::Header)
    );
    assert_eq!(
        decoded(&with(encode::ihdr(1, 0, 8, 0, 0)), 1, 0),
        Err(PngError::Header)
    );
}

#[test]
fn an_unknown_filter_type_is_refused() {
    let png = encode::png(&Spec {
        filters: &[0, 5],
        ..spec(1, 2, 0, 8, &[1, 2])
    });
    assert_eq!(decoded(&png, 1, 2), Err(PngError::Filter));
}

/// The strike's header gives the size the image must have: an `IHDR` that says another is
/// refused, before any image buffer.
#[test]
fn a_header_lying_about_its_size_is_refused() {
    let png = encode::png(&spec(2, 3, 0, 8, &[0; 6]));
    assert_eq!(decoded(&png, 2, 3), Ok(grey_rgba(2, 3, 0)));
    for (w, h) in [(3, 3), (2, 2), (3, 2)] {
        assert_eq!(
            decoded(&png, w, h),
            Err(PngError::SizeMismatch),
            "{w} x {h}"
        );
    }
}

/// A PNG of `len` bytes exactly: a 1 x 1 grey image padded with a private ancillary chunk.
fn png_of_len(len: usize) -> Vec<u8> {
    let small = encode::png(&spec(1, 1, 0, 8, &[0]));
    let mut chunks = chunks_of(&small);
    let pad = len - small.len() - 12;
    chunks.insert(1, (*b"prVt", vec![0; pad]));
    let png = png_of(&chunks);
    assert_eq!(png.len(), len);
    png
}

#[test]
fn the_compressed_byte_bound_holds() {
    let png = png_of_len(MAX_STRIKE_PNG_BYTES);
    assert_eq!(decoded(&png, 1, 1), Ok(grey_rgba(1, 1, 0)));
    let png = png_of_len(MAX_STRIKE_PNG_BYTES + 1);
    assert_eq!(decoded(&png, 1, 1), Err(PngError::TooManyBytes));
}

#[test]
fn the_side_bound_holds() {
    let side = MAX_STRIKE_SIDE_PX;
    for (w, h) in [(side, 1), (1, side)] {
        let png = encode::png(&spec(w, h, 0, 8, &vec![3; (w * h) as usize]));
        assert_eq!(decoded(&png, w, h), Ok(grey_rgba(w, h, 3)));
    }
    for (w, h) in [(side + 1, 1), (1, side + 1)] {
        let png = encode::png(&spec(w, h, 0, 8, &vec![3; (w * h) as usize]));
        assert_eq!(decoded(&png, w, h), Err(PngError::TooLarge));
    }
}

/// The decoder's two buffers (the inflated rows with their filter bytes, and the RGBA) together:
/// RGB at 322 x 465 needs one byte under the bound, RGBA at 504 x 260 four bytes over it (no
/// image within both side bounds needs exactly the bound or one byte more).
#[test]
fn the_decode_byte_bound_holds() {
    let need = |w: usize, h: usize, channels: usize| h * (1 + w * channels) + w * h * 4;
    assert_eq!(need(322, 465, 3), MAX_STRIKE_DECODE_BYTES - 1);
    assert_eq!(need(504, 260, 4), MAX_STRIKE_DECODE_BYTES + 4);
    let rgb = vec![5u8; 322 * 465 * 3];
    let png = encode::png(&spec(322, 465, 2, 8, &rgb));
    let rgba = decoded(&png, 322, 465).expect("under the bound");
    assert!(rgba.chunks(4).all(|p| p == [5, 5, 5, 255]));
    let png = encode::png(&spec(504, 260, 6, 8, &vec![5u8; 504 * 260 * 4]));
    assert_eq!(decoded(&png, 504, 260), Err(PngError::TooMuchMemory));
}

/// The decoder's buffers are wiped whether the decode works or fails: an RGBA image's rows
/// become its RGBA (the tail they drop wiped), and wiped when that is dropped; a palette image's
/// rows and the RGBA written so far when it fails.
#[test]
fn the_decoders_buffers_are_wiped() {
    use crate::atlas::wiped_by;
    let rgba = pattern_rgba(4, 3);
    let png = encode::png(&spec(4, 3, 6, 8, &rgba));
    // RGBA rows lose their filter bytes in place, and become the RGBA: the 3 bytes left at the
    // end are wiped.
    let mut out = None;
    let wiped = wiped_by(|| out = Some(decode(&png, 4, 3).expect("decodes")));
    assert_eq!(wiped, 3, "the rows' tail");
    let out = out.expect("set");
    assert_eq!(wiped_by(|| drop(out)), rgba.len(), "the RGBA, once dropped");
    // A palette index past the palette fails once the RGBA is written.
    let png = encode::png(&Spec {
        palette: &PALETTE[..1],
        ..spec(2, 1, 3, 8, &[0, 1])
    });
    let mut failed = false;
    let wiped = wiped_by(|| failed = decode(&png, 2, 1).is_err());
    assert!(failed, "the index past the palette is refused");
    assert_eq!(
        wiped,
        (1 + 2) + 8 + 4,
        "the rows, the RGBA and the palette's entry"
    );
}
