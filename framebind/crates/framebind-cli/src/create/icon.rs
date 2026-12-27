//! The placeholder app icons `create` writes: a plain square PNG of one colour for each place of
//! the Apple asset catalog, and one ICO of such PNGs for the Windows program, made here so the template folder holds no binary file (Git's text rules for the
//! folder would change a PNG's header bytes).
//!
//! An Apple picture is 8-bit RGB with no alpha channel, which the App Store requires of an icon, as
//! the gallery's icons are. A picture of the ICO is 8-bit RGBA and opaque, the form Windows
//! documents for a PNG inside an icon (from memory, not read from a page). The first row uses the PNG filter Sub and every later row the filter
//! Up, so after the first pixel every byte is 0; the compressed stream is one fixed-Huffman
//! deflate block of literals and matches at distance 1 over those zeros. Fixed codes cost at
//! least 13 bits for 258 bytes, so the 1024 px icon is about 22 KB (a dynamic code could reach
//! about 3 KB, and is not worth its code here).

/// The icon's colour, a muted blue.
const COLOUR: [u8; 3] = [0x3d, 0x5a, 0x80];

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The longest match deflate holds, and the shortest.
const MAX_MATCH: usize = 258;
const MIN_MATCH: usize = 3;

/// The length codes of deflate: the smallest length of symbols 257 to 285 and their extra bits.
const LENGTH_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];

/// The deflate block of `count` zero bytes, for the tests of the run coder.
#[cfg(test)]
pub(super) fn zeros_block(count: usize) -> Vec<u8> {
    let mut deflate = Deflate::new();
    deflate.zeros(count);
    deflate.finish()
}

/// The width and height in pixels of each picture of the ICO: the sizes the taskbar, the title bar
/// and Explorer show at the usual scales. The format holds none over 256.
const ICO_SIZES: [u16; 7] = [16, 24, 32, 48, 64, 128, 256];

/// The bytes of an ICO's header, and of one entry of its directory.
const ICO_HEADER_BYTES: usize = 6;
const ICO_ENTRY_BYTES: usize = 16;

/// An ICO with one PNG of each of [`ICO_SIZES`] in the placeholder colour.
pub(crate) fn placeholder_ico() -> Vec<u8> {
    let pictures = ICO_SIZES.map(|size| png(u32::from(size), PNG_RGBA, &rgba(COLOUR)));
    // Reserved, the type (1 is an icon) and the count, each 16 bits.
    let mut ico = vec![0, 0, 1, 0];
    ico.extend_from_slice(&little_u16(ICO_SIZES.len()));
    let mut offset = ICO_HEADER_BYTES + ICO_ENTRY_BYTES * ICO_SIZES.len();
    for (size, picture) in ICO_SIZES.iter().zip(&pictures) {
        // The width and the height in a byte each: the low byte of 256 is 0, which stands for it.
        let side = size.to_le_bytes()[0];
        // No palette, a reserved byte, one plane, 32 bits a pixel.
        ico.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        ico.extend_from_slice(&little_u32(picture.len()));
        ico.extend_from_slice(&little_u32(offset));
        offset += picture.len();
    }
    for picture in &pictures {
        ico.extend_from_slice(picture);
    }
    ico
}

/// `colour` as an opaque RGBA pixel.
const fn rgba([red, green, blue]: [u8; 3]) -> [u8; 4] {
    [red, green, blue, u8::MAX]
}

fn little_u16(number: usize) -> [u8; 2] {
    u16::try_from(number)
        .expect("a count of the placeholder fits 16 bits")
        .to_le_bytes()
}

fn little_u32(number: usize) -> [u8; 4] {
    u32::try_from(number)
        .expect("a length of the placeholder fits 32 bits")
        .to_le_bytes()
}

/// A PNG's colour types: RGB, and RGB with an alpha channel.
const PNG_RGB: u8 = 2;
const PNG_RGBA: u8 = 6;

/// A PNG of `size` by `size` pixels in the placeholder colour, with no alpha channel.
pub(super) fn placeholder_png(size: u32) -> Vec<u8> {
    png(size, PNG_RGB, &COLOUR)
}

/// A PNG of `size` by `size` pixels, each `pixel`, whose bytes are the channels of `colour_type`.
fn png(size: u32, colour_type: u8, pixel: &[u8]) -> Vec<u8> {
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&size.to_be_bytes());
    header.extend_from_slice(&size.to_be_bytes());
    // 8 bits a channel, the colours, the one compression and filter method, no interlacing.
    header.extend_from_slice(&[8, colour_type, 0, 0, 0]);
    let mut png = SIGNATURE.to_vec();
    push_chunk(&mut png, b"IHDR", &header);
    push_chunk(&mut png, b"IDAT", &compressed_rows(size as usize, pixel));
    push_chunk(&mut png, b"IEND", &[]);
    png
}

fn push_chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).expect("a chunk of the placeholder fits 32 bits");
    png.extend_from_slice(&length.to_be_bytes());
    let from = png.len();
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let crc = crc32(&png[from..]);
    png.extend_from_slice(&crc.to_be_bytes());
}

/// The zlib stream of the `size` rows: row 0 is `01`, `pixel` and zeros, every other row `02` and
/// zeros, each row one byte and `size` pixels long.
fn compressed_rows(size: usize, pixel: &[u8]) -> Vec<u8> {
    let mut deflate = Deflate::new();
    let mut adler = Adler::new();
    let zeros = pixel.len() * size;
    adler.update(&[1]);
    deflate.literal(1);
    adler.update(pixel);
    for byte in pixel {
        deflate.literal(*byte);
    }
    deflate.zeros(zeros - pixel.len());
    adler.zeros(zeros - pixel.len());
    for _ in 1..size {
        deflate.literal(2);
        deflate.zeros(zeros);
        adler.update(&[2]);
        adler.zeros(zeros);
    }
    let mut stream = vec![0x78, 0x01];
    stream.extend_from_slice(&deflate.finish());
    stream.extend_from_slice(&adler.value().to_be_bytes());
    stream
}

/// One deflate block with the fixed Huffman codes, written bit by bit.
struct Deflate {
    bytes: Vec<u8>,
    /// Bits not yet in `bytes`, the first written the lowest.
    pending: u32,
    count: u32,
}

impl Deflate {
    /// A stream that starts with the header of its one, final, fixed-Huffman block.
    fn new() -> Self {
        let mut deflate = Self {
            bytes: Vec::new(),
            pending: 0,
            count: 0,
        };
        deflate.number(1, 1);
        deflate.number(1, 2);
        deflate
    }

    /// `count` bits of `value`, the lowest first (a header or extra bits).
    fn number(&mut self, value: u32, count: u32) {
        for shift in 0..count {
            self.pending |= ((value >> shift) & 1) << self.count;
            self.count += 1;
            if self.count == 8 {
                self.bytes
                    .push(u8::try_from(self.pending).expect("eight bits"));
                self.pending = 0;
                self.count = 0;
            }
        }
    }

    /// `count` bits of a Huffman code, the highest first.
    fn code(&mut self, code: u32, count: u32) {
        for shift in (0..count).rev() {
            self.number((code >> shift) & 1, 1);
        }
    }

    /// The fixed code of literal or length symbol `symbol` (RFC 1951, 3.2.6).
    fn symbol(&mut self, symbol: u32) {
        match symbol {
            0..=143 => self.code(0x30 + symbol, 8),
            144..=255 => self.code(0x190 + symbol - 144, 9),
            256..=279 => self.code(symbol - 256, 7),
            _ => self.code(0xC0 + symbol - 280, 8),
        }
    }

    fn literal(&mut self, byte: u8) {
        self.symbol(u32::from(byte));
    }

    /// A copy of `length` bytes (3 to 258) from one byte back.
    fn repeat_previous(&mut self, length: usize) {
        let at = LENGTH_BASE
            .iter()
            .rposition(|base| *base <= length)
            .expect("a length of 3 or more");
        self.symbol(257 + u32::try_from(at).expect("a code index"));
        let extra = u32::try_from(length - LENGTH_BASE[at]).expect("a small number");
        self.number(extra, LENGTH_EXTRA[at]);
        // Distance 1 is distance code 0, five bits and no extra bits.
        self.code(0, 5);
    }

    /// `count` zero bytes: one literal, then copies of it.
    fn zeros(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        self.literal(0);
        let mut left = count - 1;
        while left > 0 {
            // A copy is 3 bytes at least; one or two left over are literals.
            if left < MIN_MATCH {
                self.literal(0);
                left -= 1;
                continue;
            }
            let take = left.min(MAX_MATCH);
            self.repeat_previous(take);
            left -= take;
        }
    }

    /// The end of the block, padded to a byte.
    fn finish(mut self) -> Vec<u8> {
        self.symbol(256);
        if self.count > 0 {
            self.bytes
                .push(u8::try_from(self.pending).expect("under eight bits"));
        }
        self.bytes
    }
}

/// The Adler-32 of a stream fed in parts.
struct Adler {
    low: u32,
    high: u32,
}

const ADLER_MODULUS: u32 = 65_521;

impl Adler {
    fn new() -> Self {
        Self { low: 1, high: 0 }
    }

    fn update(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.low = (self.low + u32::from(*byte)) % ADLER_MODULUS;
            self.high = (self.high + self.low) % ADLER_MODULUS;
        }
    }

    /// `count` zero bytes: the first sum stays, the second gains it once for each.
    fn zeros(&mut self, count: usize) {
        let count = u64::try_from(count).expect("a count fits 64 bits");
        let modulus = u64::from(ADLER_MODULUS);
        let high = (u64::from(self.high) + u64::from(self.low) * (count % modulus)) % modulus;
        self.high = u32::try_from(high).expect("under the modulus");
    }

    fn value(&self) -> u32 {
        (self.high << 16) | self.low
    }
}

/// The CRC-32 of PNG chunks (the reflected polynomial `0xEDB88320`).
pub(super) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// The Adler-32 of `bytes`.
#[cfg(test)]
pub(super) fn adler32(bytes: &[u8]) -> u32 {
    let mut adler = Adler::new();
    adler.update(bytes);
    adler.value()
}
