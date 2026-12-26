//! The placeholder icon: a PNG the tool writes (and an ICO that holds such PNGs), checked by reading its chunks back and
//! inflating its fixed-Huffman stream with a decoder of the test's own.

use crate::create::icon::{adler32, crc32, placeholder_ico, placeholder_png, zeros_block};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The icon's colour, as the PNG holds it.
const COLOUR: [u8; 3] = [0x3d, 0x5a, 0x80];

/// A chunk of a PNG: its type and data, after its length and CRC were checked.
fn chunks(png: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    assert_eq!(png[..8], SIGNATURE);
    let mut found = Vec::new();
    let mut at = 8;
    while at < png.len() {
        let length = u32::from_be_bytes(png[at..at + 4].try_into().expect("4 bytes")) as usize;
        let kind: [u8; 4] = png[at + 4..at + 8].try_into().expect("4 bytes");
        let data = png[at + 8..at + 8 + length].to_vec();
        let stored = u32::from_be_bytes(
            png[at + 8 + length..at + 12 + length]
                .try_into()
                .expect("4 bytes"),
        );
        assert_eq!(
            stored,
            crc32(&png[at + 4..at + 8 + length]),
            "{kind:?}: CRC"
        );
        found.push((kind, data));
        at += 12 + length;
    }
    assert_eq!(at, png.len(), "no byte after the last chunk");
    found
}

/// Reads bits of a deflate stream, least significant first.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        let byte = self.bytes[self.at / 8];
        let bit = (byte >> (self.at % 8)) & 1;
        self.at += 1;
        u32::from(bit)
    }

    /// `count` bits as a number, the first read the lowest (extra bits, headers).
    fn number(&mut self, count: u32) -> u32 {
        (0..count).fold(0, |value, shift| value | (self.bit() << shift))
    }

    /// `count` bits of a Huffman code, the first read the highest.
    fn code(&mut self, count: u32) -> u32 {
        (0..count).fold(0, |value, _| (value << 1) | self.bit())
    }
}

const LENGTH_BASE: [u32; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

/// The next symbol of a block with the fixed literal and length code (RFC 1951, 3.2.6).
fn fixed_symbol(bits: &mut Bits<'_>) -> u32 {
    let seven = bits.code(7);
    if seven <= 0b001_0111 {
        return 256 + seven;
    }
    let eight = (seven << 1) | bits.bit();
    match eight {
        0x30..=0xBF => eight - 0x30,
        0xC0..=0xC7 => 280 + eight - 0xC0,
        _ => {
            let nine = (eight << 1) | bits.bit();
            144 + nine - 0x190
        }
    }
}

/// The bytes inside a zlib stream of one fixed-Huffman block whose matches are all at distance
/// 1, its Adler-32 checked. A distance other than 1, another block type or a header that is not
/// zlib's fails.
fn inflate(zlib: &[u8]) -> Vec<u8> {
    assert_eq!(zlib[..2], [0x78, 0x01]);
    assert_eq!(
        (u16::from(zlib[0]) * 256 + u16::from(zlib[1])) % 31,
        0,
        "header check"
    );
    let raw = inflate_block(&zlib[2..zlib.len() - 4]);
    let adler = u32::from_be_bytes(zlib[zlib.len() - 4..].try_into().expect("4 bytes"));
    assert_eq!(adler, adler32(&raw), "Adler-32");
    raw
}

/// The bytes of one fixed-Huffman block whose matches are all at distance 1.
fn inflate_block(body: &[u8]) -> Vec<u8> {
    let mut bits = Bits { bytes: body, at: 0 };
    assert_eq!(bits.number(1), 1, "the one block is the last");
    assert_eq!(bits.number(2), 1, "a fixed-Huffman block");
    let mut raw: Vec<u8> = Vec::new();
    loop {
        match fixed_symbol(&mut bits) {
            256 => break,
            literal if literal < 256 => raw.push(u8::try_from(literal).expect("a byte")),
            symbol => {
                let at = (symbol - 257) as usize;
                let length = LENGTH_BASE[at] + bits.number(LENGTH_EXTRA[at]);
                assert_eq!(bits.code(5), 0, "distance code 0 is distance 1");
                let last = *raw.last().expect("a match follows a byte");
                raw.extend(std::iter::repeat_n(last, length as usize));
            }
        }
    }
    let used = bits.at.div_ceil(8);
    assert_eq!(used, body.len(), "no byte after the end of the block");
    raw
}

/// The pixels of an 8-bit RGB image as `size` rows of `size` pixels, after the PNG filters
/// None, Sub and Up are undone.
fn pixels(raw: &[u8], size: usize) -> Vec<Vec<[u8; 3]>> {
    let row = 1 + 3 * size;
    assert_eq!(raw.len(), row * size, "rows");
    let mut rows: Vec<Vec<u8>> = Vec::new();
    for line in raw.chunks(row) {
        let mut bytes = line[1..].to_vec();
        for at in 0..bytes.len() {
            let left = if at >= 3 { bytes[at - 3] } else { 0 };
            let up = rows.last().map_or(0, |above| above[at]);
            let add = match line[0] {
                0 => 0,
                1 => left,
                2 => up,
                other => panic!("filter {other}"),
            };
            bytes[at] = bytes[at].wrapping_add(add);
        }
        rows.push(bytes);
    }
    rows.iter()
        .map(|bytes| {
            bytes
                .chunks(3)
                .map(|pixel| pixel.try_into().expect("3 bytes"))
                .collect()
        })
        .collect()
}

#[test]
fn the_checksums_match_their_known_vectors() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(adler32(b""), 1);
    // A run long enough for the second sum to wrap at 65521: 70,000 zeros.
    assert_eq!(adler32(&[0; 70_000]), (4479 << 16) | 1);
}

#[test]
fn each_size_is_a_valid_png() {
    for size in [16_u32, 32, 64, 128, 256, 512, 1024] {
        let png = placeholder_png(size);
        let parts = chunks(&png);
        let kinds: Vec<&[u8]> = parts.iter().map(|(kind, _)| kind.as_slice()).collect();
        assert_eq!(kinds, [b"IHDR".as_slice(), b"IDAT", b"IEND"], "{size}");
        let header = &parts[0].1;
        assert_eq!(header[..4], size.to_be_bytes(), "{size}: width");
        assert_eq!(header[4..8], size.to_be_bytes(), "{size}: height");
        assert_eq!(
            header[8..],
            [8, 2, 0, 0, 0],
            "8 bits, RGB, no alpha, no interlace"
        );
        assert!(parts[2].1.is_empty());
    }
}

#[test]
fn every_pixel_is_the_icons_colour() {
    for size in [16_usize, 64, 1024] {
        let png = placeholder_png(u32::try_from(size).expect("fits"));
        let parts = chunks(&png);
        let image = pixels(&inflate(&parts[1].1), size);
        assert_eq!(image.len(), size);
        assert!(
            image.iter().flatten().all(|pixel| *pixel == COLOUR),
            "{size}: a pixel of another colour"
        );
    }
}

#[test]
fn the_icons_are_small() {
    assert!(
        placeholder_png(1024).len() < 30_000,
        "{}",
        placeholder_png(1024).len()
    );
    let total: usize = [1024_u32, 512, 256, 128, 64, 32, 16]
        .into_iter()
        .map(|size| placeholder_png(size).len())
        .sum();
    assert!(total < 40_000, "{total} bytes for the seven icons");
}

#[test]
fn the_icon_is_the_same_bytes_each_time() {
    assert_eq!(placeholder_png(64), placeholder_png(64));
    assert_ne!(placeholder_png(64), placeholder_png(32));
}

#[test]
fn zero_runs_of_every_short_length_round_trip() {
    for count in 0..=1100 {
        assert_eq!(
            inflate_block(&zeros_block(count)),
            vec![0; count],
            "{count}"
        );
    }
}

#[test]
fn a_long_run_uses_the_longest_copies() {
    // A literal, five copies of 258 and two literals: 3 header bits, 8 + 5 * 13 + 2 * 8 bits
    // and the 7-bit end of the block make 99 bits, which is 13 bytes.
    assert_eq!(zeros_block(1 + 258 * 5 + 2).len(), 13);
}

/// A little-endian number of `bytes`, at most four of them.
fn little(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .rev()
        .fold(0, |value, byte| (value << 8) | usize::from(*byte))
}

/// The pictures of an ICO file: the width and height its directory gives, and the picture's
/// bytes. The directory's fixed fields are checked, and that the pictures follow it with no gap.
fn pictures(ico: &[u8]) -> Vec<(usize, usize, &[u8])> {
    assert_eq!(ico[..4], [0, 0, 1, 0], "an icon file");
    let count = little(&ico[4..6]);
    let mut next = 6 + 16 * count;
    let found = (0..count)
        .map(|at| {
            let entry = &ico[6 + 16 * at..22 + 16 * at];
            // 0 stands for 256.
            let side = |byte: u8| if byte == 0 { 256 } else { usize::from(byte) };
            assert_eq!(entry[2..8], [0, 0, 1, 0, 32, 0], "one plane, 32 bits");
            let (length, offset) = (little(&entry[8..12]), little(&entry[12..16]));
            assert_eq!(offset, next, "picture {at} follows the one before it");
            next += length;
            (side(entry[0]), side(entry[1]), &ico[offset..next])
        })
        .collect();
    assert_eq!(next, ico.len(), "no byte after the last picture");
    found
}

#[test]
fn the_ico_holds_each_size_once() {
    let ico = placeholder_ico();
    let sizes: Vec<usize> = pictures(&ico).iter().map(|(width, ..)| *width).collect();
    assert_eq!(sizes, [16, 24, 32, 48, 64, 128, 256]);
}

/// Windows documents a PNG inside an icon as 32 bits a pixel with an alpha channel.
#[test]
fn each_ico_picture_is_opaque_and_coloured() {
    let ico = placeholder_ico();
    for (width, height, png) in pictures(&ico) {
        assert_eq!(width, height);
        let side = u32::try_from(width).expect("fits");
        let parts = chunks(png);
        let header = &parts[0].1;
        assert_eq!(header[..4], side.to_be_bytes(), "{width}: width");
        assert_eq!(header[4..8], side.to_be_bytes(), "{width}: height");
        assert_eq!(header[8..], [8, 6, 0, 0, 0], "{width}: 8 bits, RGBA");
        let raw = inflate(&parts[1].1);
        let row = 1 + 4 * width;
        assert_eq!(raw.len(), row * width, "{width}: rows");
        // Sub of one pixel then zeros repeats it along the row; Up of zeros repeats the row.
        let [red, green, blue] = COLOUR;
        assert_eq!(raw[..5], [1, red, green, blue, 255], "{width}: first pixel");
        assert!(raw[5..row].iter().all(|byte| *byte == 0), "{width}: row 0");
        for line in raw.chunks(row).skip(1) {
            assert_eq!(line[0], 2, "{width}: filter");
            assert!(line[1..].iter().all(|byte| *byte == 0), "{width}: a row");
        }
    }
}
