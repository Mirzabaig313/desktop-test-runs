//! The file's structure: the signature, chunk lengths, CRCs and chunk order.

use super::encode::{self, Deflate, Spec};
use super::{chunks_of, decoded, grey_rgba, pattern_rgba, png_of, spec};
use crate::raster::png::PngError;

/// A 2 x 2 grey image of 4s, as chunks.
fn small() -> Vec<([u8; 4], Vec<u8>)> {
    chunks_of(&encode::png(&spec(2, 2, 0, 8, &[4; 4])))
}

#[test]
fn a_bad_signature_is_refused() {
    let mut png = png_of(&small());
    png[1] = b'Q';
    assert_eq!(decoded(&png, 2, 2), Err(PngError::NotPng));
    assert_eq!(decoded(&png[..7], 2, 2), Err(PngError::NotPng));
}

#[test]
fn every_chunks_crc_is_checked() {
    let good = png_of(&small());
    assert_eq!(decoded(&good, 2, 2), Ok(grey_rgba(2, 2, 4)));
    // The last byte of each chunk's CRC: the header's, the image data's and the end's.
    let mut ends = Vec::new();
    let mut at = 8;
    for (_, data) in small() {
        at += 12 + data.len();
        ends.push(at - 1);
    }
    for end in ends {
        let mut png = good.clone();
        png[end] ^= 0x80;
        assert_eq!(
            decoded(&png, 2, 2),
            Err(PngError::Crc),
            "the CRC ending at {end}"
        );
    }
    // A skipped chunk's CRC is checked too.
    let mut chunks = small();
    chunks.insert(1, (*b"tEXt", b"Comment\0x".to_vec()));
    let mut png = png_of(&chunks);
    let text_crc = 8 + 25 + 12 + 9 - 1;
    png[text_crc] ^= 1;
    assert_eq!(decoded(&png, 2, 2), Err(PngError::Crc));
}

#[test]
fn a_chunk_past_the_file_is_refused() {
    let png = png_of(&small());
    // Cut inside the end chunk, and inside the image data.
    for cut in [png.len() - 1, png.len() - 14] {
        assert_eq!(
            decoded(&png[..cut], 2, 2),
            Err(PngError::Chunk),
            "cut at {cut}"
        );
    }
    // A length over 2^31 - 1, and one past the file.
    for len in [0x8000_0000u32, 1000] {
        let mut png = png.clone();
        png[33..37].copy_from_slice(&len.to_be_bytes());
        assert_eq!(decoded(&png, 2, 2), Err(PngError::Chunk), "length {len}");
    }
}

#[test]
fn chunks_out_of_order_are_refused() {
    let base = small();
    let (ihdr, idat, iend) = (base[0].clone(), base[1].clone(), base[2].clone());
    let plte = (*b"PLTE", vec![0; 3]);
    let cases = [
        // No header first, a second header, no end, no image data.
        vec![idat.clone(), ihdr.clone(), iend.clone()],
        vec![ihdr.clone(), ihdr.clone(), idat.clone(), iend.clone()],
        vec![ihdr.clone(), idat.clone()],
        vec![ihdr.clone(), iend.clone()],
        // A palette after the image data, and a second palette.
        vec![ihdr.clone(), idat.clone(), plte.clone(), iend.clone()],
        vec![
            ihdr.clone(),
            plte.clone(),
            plte.clone(),
            idat.clone(),
            iend.clone(),
        ],
        // A transparency after the image data.
        vec![
            ihdr.clone(),
            idat.clone(),
            (*b"tRNS", vec![0]),
            iend.clone(),
        ],
    ];
    for (i, chunks) in cases.iter().enumerate() {
        let want = if i == 0 {
            PngError::NotPng
        } else {
            PngError::Chunk
        };
        assert_eq!(decoded(&png_of(chunks), 2, 2), Err(want), "case {i}");
    }
}

/// The image data may be split over several `IDAT` chunks, even inside a code; they must
/// follow one another.
#[test]
fn image_data_split_over_chunks_decodes() {
    let rgba = pattern_rgba(9, 7);
    for deflate in [Deflate::Stored, Deflate::Fixed, Deflate::Dynamic] {
        for idat_chunks in [2, 7, 400] {
            let png = encode::png(&Spec {
                deflate,
                idat_chunks,
                filters: &[4, 1],
                ..spec(9, 7, 6, 8, &rgba)
            });
            assert_eq!(
                decoded(&png, 9, 7).as_deref(),
                Ok(&rgba[..]),
                "{deflate:?} in {idat_chunks} chunks"
            );
        }
    }
    let mut chunks = chunks_of(&encode::png(&Spec {
        idat_chunks: 2,
        ..spec(9, 7, 6, 8, &rgba)
    }));
    chunks.insert(2, (*b"tEXt", b"a\0b".to_vec()));
    assert_eq!(decoded(&png_of(&chunks), 9, 7), Err(PngError::Chunk));
}

/// An unknown chunk whose first letter is upper case is critical: the image cannot be read
/// without it.
#[test]
fn unknown_critical_chunks_are_refused() {
    let mut chunks = small();
    chunks.insert(1, (*b"CgBI", vec![0; 4]));
    assert_eq!(decoded(&png_of(&chunks), 2, 2), Err(PngError::Chunk));
}

/// Ancillary chunks are skipped: colour space chunks, text, and an animated PNG's frames
/// (its default image is drawn).
#[test]
fn ancillary_chunks_are_skipped() {
    let mut chunks = small();
    let extra = [
        (*b"gAMA", 45_455u32.to_be_bytes().to_vec()),
        (*b"sRGB", vec![0]),
        (*b"iCCP", b"p\0\0\x78\x01\x03\x00\x00\x00\x00\x01".to_vec()),
        (
            *b"acTL",
            [1u32, 0].iter().flat_map(|v| v.to_be_bytes()).collect(),
        ),
        (*b"fcTL", vec![0; 26]),
    ];
    for (i, chunk) in extra.into_iter().enumerate() {
        chunks.insert(1 + i, chunk);
    }
    chunks.insert(chunks.len() - 1, (*b"fdAT", vec![0, 0, 0, 1, 9, 9]));
    chunks.insert(chunks.len() - 1, (*b"tEXt", b"Title\0x".to_vec()));
    assert_eq!(decoded(&png_of(&chunks), 2, 2), Ok(grey_rgba(2, 2, 4)));
}

/// What follows the end chunk is not read.
#[test]
fn bytes_after_the_end_are_ignored() {
    let mut png = png_of(&small());
    png.extend([1, 2, 3]);
    assert_eq!(decoded(&png, 2, 2), Ok(grey_rgba(2, 2, 4)));
}
