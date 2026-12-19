//! Tests of the PNG decoder, and the PNG writer and strike tables they share with the strike
//! tests. Every PNG here is made by [`encode`], whose CRC-32, Adler-32 and Huffman codes are its
//! own, or by zlib 1.2.12 (the vectors of `inflate.rs`).

use super::{Checksums, PngError, decode, decode_with};
use encode::{Deflate, Spec};

mod chunks;
pub(crate) mod encode;
pub(crate) mod fonts;
mod image;
mod inflate;

/// A spec of `rows` (packed samples, `h` rows) with no palette, filter 0, stored blocks and one
/// `IDAT` chunk.
fn spec(w: u32, h: u32, color_type: u8, depth: u8, rows: &[u8]) -> Spec<'_> {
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

/// `w` x `h` RGBA pixels of a pattern with every byte value in each channel.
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

/// The RGBA the decoder made of `png`, a `w` x `h` image, copied out of its wiped buffer.
fn decoded(png: &[u8], w: u32, h: u32) -> Result<Vec<u8>, PngError> {
    decode(png, w, h).map(|rgba| rgba.to_vec())
}

/// `png`'s chunks as (type, data), after the signature.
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

/// A PNG of these chunks, each with its right CRC.
fn png_of(chunks: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = encode::SIGNATURE.to_vec();
    for (kind, data) in chunks {
        out.extend(encode::chunk(kind, data));
    }
    out
}

/// A `w` x `h` grey image of 8 bits whose `IDAT` holds `stream` as it is: a zlib stream made by
/// hand for a test of the inflater.
fn grey_with_stream(w: u32, h: u32, stream: &[u8]) -> Vec<u8> {
    png_of(&[
        (*b"IHDR", encode::ihdr(w, h, 8, 0, 0)),
        (*b"IDAT", stream.to_vec()),
        (*b"IEND", Vec::new()),
    ])
}

/// The rows of a `w` x `h` grey image of 8 bits whose every pixel is `value`, each with its
/// filter byte 0: what an inflater must produce for it.
fn grey_raw(w: u32, h: u32, value: u8) -> Vec<u8> {
    (0..h)
        .flat_map(|_| std::iter::once(0).chain(std::iter::repeat_n(value, w as usize)))
        .collect()
}

/// RGBA of a grey `w` x `h` image whose every pixel is `value`.
fn grey_rgba(w: u32, h: u32, value: u8) -> Vec<u8> {
    [value, value, value, 255].repeat((w * h) as usize)
}

#[test]
fn checksums_are_skipped_only_when_asked() {
    let rows = [7u8; 4];
    let mut png = encode::png(&spec(2, 2, 0, 8, &rows));
    // The last byte of the image data's chunk is its CRC's; the Adler-32 ends its data.
    let idat_end = png.len() - 12;
    png[idat_end - 5] ^= 1;
    png[idat_end - 1] ^= 1;
    assert_eq!(decoded(&png, 2, 2), Err(PngError::Crc));
    let skipped = decode_with(&png, 2, 2, Checksums::Skip).map(|rgba| rgba.to_vec());
    assert_eq!(skipped, Ok(grey_rgba(2, 2, 7)));
}

/// Three PNGs from Noto Color Emoji's `CBDT` strikes (`tests/fixtures/noto-png/`, OFL): an
/// 8-bit and a 4-bit palette flag and its one RGBA PNG, each 136 by 128 px.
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

/// The real PNGs decode, with see-through and opaque pixels where a flag on a clear ground has
/// them.
#[test]
fn noto_pngs_decode() {
    for (name, png) in NOTO_PNGS {
        let rgba = decoded(png, 136, 128).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(rgba.len(), 136 * 128 * 4, "{name}");
        let alphas: Vec<u8> = rgba.chunks(4).map(|p| p[3]).collect();
        assert!(alphas.contains(&0) && alphas.contains(&255), "{name}");
    }
}

/// The `png` fuzz target's seeds, written to the folder `PNG_FUZZ_SEEDS` names (the testing
/// guide's seed step): images of every colour type the decoder reads, every row filter and
/// block kind, image data over several chunks, the zlib vectors, and the three Noto PNGs, each
/// once with its checksums checked (a last byte of 0) and once without (1). Without the
/// variable it writes nothing and checks that each seed decodes.
#[test]
fn fuzz_seeds_decode_and_are_written_on_request() {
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
    for (name, png) in &seeds {
        let size = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().expect("4 bytes"));
        assert!(decode(png, size(16), size(20)).is_ok(), "{name} decodes");
    }
    let Some(dir) = std::env::var_os("PNG_FUZZ_SEEDS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    for (name, png) in seeds {
        for (suffix, mode) in [("", 0u8), ("-skip", 1)] {
            let mut file = png.clone();
            file.push(mode);
            std::fs::write(dir.join(format!("{name}{suffix}")), file).expect("the seed is written");
        }
    }
}
