//! Tests of the PNG decoder. Every PNG here is made by [`encode`], which shares no code with the
//! decoder, by zlib 1.2.12, or taken from Noto Color Emoji.

use super::{Checksums, PngError, decode, decode_with};
use encode::{Deflate, Spec};

mod chunks;
pub(crate) mod encode;
mod filter;
pub(crate) mod fonts;
mod image;
mod inflate;

/// No palette, filter 0, stored blocks and one `IDAT` chunk.
pub(crate) fn spec(w: u32, h: u32, color_type: u8, depth: u8, rows: &[u8]) -> Spec<'_> {
    Spec {
        w,
        h,
        color_type,
        depth,
        rows,
        filters: &[0],
        deflate: Deflate::Stored,
        idat_chunks: 1,
        palette: &[],
        trns: &[],
    }
}

/// A pattern with every byte value in each channel.
fn pattern_rgba(w: u32, h: u32) -> Vec<u8> {
    (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            [
                (x * 37 + y * 11) as u8,
                ((x * 5) ^ (y * 3)) as u8,
                (x + y * 7) as u8,
                if (x + y) % 3 == 0 { 255 } else { (x * y) as u8 },
            ]
        })
        .collect()
}

fn decoded(png: &[u8], w: u32, h: u32) -> Result<Vec<u8>, PngError> {
    decode(png, w, h).map(|rgba| rgba.to_vec())
}

/// As (type, data), after the signature.
fn chunks_of(png: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 8;
    while at + 12 <= png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().expect("4 bytes")) as usize;
        let kind: [u8; 4] = png[at + 4..at + 8].try_into().expect("4 bytes");
        out.push((kind, png[at + 8..at + 8 + len].to_vec()));
        at += 12 + len;
    }
    out
}

/// Each chunk gets its right CRC.
fn png_of(chunks: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = encode::SIGNATURE.to_vec();
    for (kind, data) in chunks {
        out.extend(encode::chunk(kind, data));
    }
    out
}

/// A `w` x `h` 8-bit grey image whose `IDAT` holds `stream` as it is.
fn grey_with_stream(w: u32, h: u32, stream: &[u8]) -> Vec<u8> {
    png_of(&[
        (*b"IHDR", encode::ihdr(w, h, 8, 0, 0)),
        (*b"IDAT", stream.to_vec()),
        (*b"IEND", Vec::new()),
    ])
}

/// The rows of a grey image of `value`, each with its filter byte 0.
fn grey_raw(w: u32, h: u32, value: u8) -> Vec<u8> {
    (0..h)
        .flat_map(|_| std::iter::once(0).chain(std::iter::repeat_n(value, w as usize)))
        .collect()
}

fn grey_rgba(w: u32, h: u32, value: u8) -> Vec<u8> {
    [value, value, value, 255].repeat((w * h) as usize)
}

#[test]
fn checksums_are_skipped_only_when_asked() {
    use crate::raster::work::Work;
    let rows = [7u8; 4];
    let mut png = encode::png(&spec(2, 2, 0, 8, &rows));
    // The Adler-32 ends the image data.
    let idat_end = png.len() - 12;
    png[idat_end - 5] ^= 1;
    png[idat_end - 1] ^= 1;
    assert_eq!(decoded(&png, 2, 2), Err(PngError::Crc));
    let skipped =
        decode_with(&png, 2, 2, Checksums::Skip, &Work::unbounded()).map(|rgba| rgba.to_vec());
    assert_eq!(skipped, Ok(grey_rgba(2, 2, 7)));
}

/// From Noto Color Emoji's `CBDT` strikes (OFL): an 8-bit and a 4-bit palette flag and an RGBA PNG,
/// each 136 by 128 px.
const NOTO_PNGS: [(&str, &[u8]); 3] = [
    (
        "noto-flag-palette8",
        include_bytes!("../../../../tests/fixtures/noto-png/flag-palette8.png"),
    ),
    (
        "noto-flag-palette4",
        include_bytes!("../../../../tests/fixtures/noto-png/flag-palette4.png"),
    ),
    (
        "noto-rgba",
        include_bytes!("../../../../tests/fixtures/noto-png/emoji-rgba.png"),
    ),
];

#[test]
fn noto_pngs_decode() {
    for (name, png) in NOTO_PNGS {
        let rgba = decoded(png, 136, 128).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(rgba.len(), 136 * 128 * 4, "{name}");
        let alphas: Vec<u8> = rgba.chunks(4).map(|p| p[3]).collect();
        assert!(alphas.contains(&0) && alphas.contains(&255), "{name}");
    }
}

/// The PNGs the `strike_png` fuzz target starts from.
pub(crate) fn seed_pngs() -> Vec<(String, Vec<u8>)> {
    let rgba = pattern_rgba(7, 5);
    let grey: Vec<u8> = (0..35).map(|i| (i * 7) as u8).collect();
    let pal4 = [0x01u8, 0x23, 0x30, 0x12, 0x23, 0x10, 0x32, 0x00, 0x13, 0x20];
    let palette = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [9, 8, 7]];
    let mut seeds: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, deflate) in [Deflate::Stored, Deflate::Fixed, Deflate::Dynamic]
        .iter()
        .enumerate()
    {
        let images = [
            ("rgba", spec(7, 5, 6, 8, &rgba)),
            ("grey", spec(7, 5, 0, 8, &grey)),
            (
                "palette4",
                Spec {
                    palette: &palette,
                    trns: &[0, 128],
                    ..spec(4, 5, 3, 4, &pal4)
                },
            ),
        ];
        for (name, image) in images {
            let image = Spec {
                filters: &[0, 1, 2, 3, 4],
                deflate: *deflate,
                idat_chunks: 1 + i,
                ..image
            };
            seeds.push((format!("{name}-{i}"), encode::png(&image)));
        }
    }
    for (name, stream) in inflate::vectors() {
        seeds.push((format!("zlib-{name}"), grey_with_stream(64, 32, &stream)));
    }
    for (name, png) in NOTO_PNGS {
        seeds.push((name.to_string(), png.to_vec()));
    }
    seeds
}

#[test]
fn seed_pngs_decode() {
    for (name, png) in seed_pngs() {
        let size = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().expect("4 bytes"));
        assert!(decode(&png, size(16), size(20)).is_ok(), "{name} decodes");
    }
}
