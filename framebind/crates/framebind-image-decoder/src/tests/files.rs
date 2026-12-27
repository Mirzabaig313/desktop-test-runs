//! Picture files made in code, whole and hostile. What a test compares the decoder's answer with is
//! what was written here, so the writers are plain: PNG with stored or run-length data, JPEG with
//! flat blocks, and the container of WebP by hand. Lossy and lossless WebP data and LZW codes come
//! from the packages' own writers, whose input is the expected picture.

/// Bits put in bytes, the first one lowest, as deflate, lossless WebP and GIF have them.
#[derive(Default)]
pub(crate) struct LowBits {
    pub(crate) bytes: Vec<u8>,
    used: u32,
}

impl LowBits {
    pub(crate) fn put(&mut self, value: u32, count: u32) {
        for bit in 0..count {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let last = self.bytes.last_mut().expect("just pushed");
            *last |= (((value >> bit) & 1) as u8) << (self.used % 8);
            self.used += 1;
        }
    }

    /// A Huffman code, whose highest bit comes first.
    fn put_code(&mut self, code: u32, count: u32) {
        for bit in (0..count).rev() {
            self.put(code >> bit, 1);
        }
    }
}

// PNG

pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 * (crc & 1));
        }
    }
    !crc
}

/// A PNG chunk with its length and checksum.
pub(crate) fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = (data.len() as u32).to_be_bytes().to_vec();
    chunk.extend(kind);
    chunk.extend(data);
    let crc = crc32(&chunk[4..]);
    chunk.extend(crc.to_be_bytes());
    chunk
}

/// The header chunk's data.
pub(crate) fn ihdr((width, height): (u32, u32), depth: u8, color: u8, interlaced: bool) -> Vec<u8> {
    let mut data = width.to_be_bytes().to_vec();
    data.extend(height.to_be_bytes());
    data.extend([depth, color, 0, 0, interlaced.into()]);
    data
}

/// A PNG of these chunks between the signature and the end chunk.
pub(crate) fn png_of(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in chunks {
        file.extend(png_chunk(kind, data));
    }
    file.extend(png_chunk(b"IEND", &[]));
    file
}

/// `data` in deflate's stored blocks, in zlib's wrapping.
pub(crate) fn stored_zlib(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let blocks = data.chunks(65_535).count();
    for (index, block) in data.chunks(65_535).enumerate() {
        out.push(u8::from(index + 1 == blocks));
        out.extend((block.len() as u16).to_le_bytes());
        out.extend((!(block.len() as u16)).to_le_bytes());
        out.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    out.extend(((b << 16) | a).to_be_bytes());
    out
}

/// `count` zeros, rounded up to one and a multiple of 258, about 160 of them to a byte.
pub(crate) fn zeros_zlib(count: usize) -> Vec<u8> {
    let mut bits = LowBits::default();
    // The last block, with the fixed codes: the byte 0, then runs of 258 from one byte back.
    bits.put(1, 1);
    bits.put(1, 2);
    bits.put_code(0x30, 8);
    let runs = count.saturating_sub(1).div_ceil(258);
    for _ in 0..runs {
        bits.put_code(0xc5, 8);
        bits.put_code(0, 5);
    }
    bits.put_code(0, 7);
    let mut out = vec![0x78, 0x01];
    out.extend(bits.bytes);
    let sum = ((1 + runs * 258) % 65_521) as u32;
    out.extend(((sum << 16) | 1).to_be_bytes());
    out
}

/// `count` bytes or a few more of deflate blocks that bring codes of their own and no data. Each is
/// 12 bytes that a reader builds two tables from.
pub(crate) fn empty_blocks_zlib(count: usize) -> Vec<u8> {
    let mut bits = LowBits::default();
    while bits.bytes.len() < count {
        // Not the last block, codes of its own: 257 symbols, 1 distance, and all 19 lengths' codes.
        for (value, size) in [(0, 1), (2, 2), (0, 5), (0, 5), (15, 4)] {
            bits.put(value, size);
        }
        // Of the lengths, 1 has the code 0 and a run of zeros, 18, the code 1.
        for length in [
            16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
        ] {
            bits.put(u32::from(matches!(length, 1 | 18)), 3);
        }
        // Symbol 0 has 1 bit, 255 symbols have none, the end mark has 1, and the distance has 1.
        for (value, size) in [(0, 1), (1, 1), (127, 7), (1, 1), (106, 7), (0, 1), (0, 1)] {
            bits.put(value, size);
        }
        // The end mark.
        bits.put(1, 1);
    }
    [&[0x78, 0x01][..], &bits.bytes].concat()
}

/// Rows of `row_bytes`, each after the number of a filter that changes nothing.
pub(crate) fn unfiltered(data: &[u8], row_bytes: usize) -> Vec<u8> {
    data.chunks(row_bytes)
        .flat_map(|row| [&[0], row].concat())
        .collect()
}

/// A PNG of 8-bit samples, 1 to 4 a pixel.
pub(crate) fn png(sides: (u32, u32), samples: u8, data: &[u8]) -> Vec<u8> {
    let color = [0, 4, 2, 6][usize::from(samples) - 1];
    let rows = unfiltered(data, sides.0 as usize * usize::from(samples));
    png_of(&[
        (b"IHDR", &ihdr(sides, 8, color, false)),
        (b"IDAT", &stored_zlib(&rows)),
    ])
}

/// The rows of `data`'s seven passes.
pub(crate) fn interlaced_rows(sides: (u32, u32), pixel_bytes: usize, data: &[u8]) -> Vec<u8> {
    let (width, height) = (sides.0 as usize, sides.1 as usize);
    let mut rows = Vec::new();
    // Where each pass starts and how far it steps, across and down.
    for (left, top, across, down) in [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ] {
        if left >= width {
            continue;
        }
        for y in (top..height).step_by(down) {
            rows.push(0);
            for x in (left..width).step_by(across) {
                let at = (y * width + x) * pixel_bytes;
                rows.extend(&data[at..at + pixel_bytes]);
            }
        }
    }
    rows
}

// JPEG

/// How a JPEG's scans are ordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scans {
    /// One scan with every component.
    Together,
    /// A baseline scan for each component.
    Apart,
    /// The means of all blocks first, then the rest of each component, in a progressive file.
    Progressive,
}

/// A JPEG of flat blocks.
pub(crate) struct Jpeg<'a> {
    pub(crate) sides: (u16, u16),
    /// The sampling factors of each component, across and down.
    pub(crate) components: &'a [(u8, u8)],
    pub(crate) scans: Scans,
    /// Segments after the start: a marker and its data.
    pub(crate) segments: &'a [(u8, &'a [u8])],
}

/// Marks a three-component file as RGB and a four-component one as CMYK.
pub(crate) const ADOBE_PLAIN: (u8, &[u8]) = (0xee, b"Adobe\0\x64\0\0\0\0\0");

/// Entropy-coded data: the highest bit first, and a zero after each 0xff.
#[derive(Default)]
struct HighBits {
    bytes: Vec<u8>,
    pending: u32,
    count: u32,
}

impl HighBits {
    fn put(&mut self, value: u32, count: u32) {
        for bit in (0..count).rev() {
            self.pending = (self.pending << 1) | ((value >> bit) & 1);
            self.count += 1;
            if self.count == 8 {
                self.bytes.push(self.pending as u8);
                if self.pending == 0xff {
                    self.bytes.push(0);
                }
                (self.pending, self.count) = (0, 0);
            }
        }
    }

    /// The mean of a block, as the difference from the one before it, in our code: the count of its
    /// bits in 4 bits, then the bits.
    fn put_mean(&mut self, difference: i32) {
        let bits = 32 - difference.unsigned_abs().leading_zeros();
        self.put(bits, 4);
        let value = if difference < 0 {
            difference + (1 << bits) - 1
        } else {
            difference
        };
        self.put(value as u32, bits);
    }

    fn finish(mut self) -> Vec<u8> {
        while self.count != 0 {
            self.put(1, 1);
        }
        self.bytes
    }
}

fn jpeg_segment(marker: u8, data: &[u8]) -> Vec<u8> {
    let mut segment = vec![0xff, marker];
    segment.extend((data.len() as u16 + 2).to_be_bytes());
    segment.extend(data);
    segment
}

impl Jpeg<'_> {
    fn most(&self) -> (usize, usize) {
        let across = self.components.iter().map(|c| c.0).max().expect("one");
        let down = self.components.iter().map(|c| c.1).max().expect("one");
        (across.into(), down.into())
    }

    /// The file, with `level(component, x, y)` as every sample of that component's block.
    pub(crate) fn file(&self, level: impl Fn(usize, usize, usize) -> u8) -> Vec<u8> {
        let mut file = vec![0xff, 0xd8];
        for (marker, data) in self.segments {
            file.extend(jpeg_segment(*marker, data));
        }
        // Every step of the quantisation is 8, so a block's mean is its level less 128.
        file.extend(jpeg_segment(0xdb, &[&[0][..], &[8; 64]].concat()));
        file.extend(self.frame());
        // The means' code: 0 to 11 bits, 4 bits for each count. The rest's code: only "no more".
        let mut means = vec![0x00, 0, 0, 0, 12];
        means.extend([0; 12]);
        means.extend(0..12);
        file.extend(jpeg_segment(0xc4, &means));
        let mut rest = vec![0x10, 1];
        rest.extend([0; 15]);
        rest.push(0);
        file.extend(jpeg_segment(0xc4, &rest));
        let all: Vec<usize> = (0..self.components.len()).collect();
        match self.scans {
            Scans::Together => file.extend(self.scan(&all, (0, 63), &level)),
            Scans::Apart => {
                for component in all {
                    file.extend(self.scan(&[component], (0, 63), &level));
                }
            }
            Scans::Progressive => {
                file.extend(self.scan(&all, (0, 0), &level));
                for component in all {
                    file.extend(self.scan(&[component], (1, 63), &level));
                }
            }
        }
        file.extend([0xff, 0xd9]);
        file
    }

    fn frame(&self) -> Vec<u8> {
        let mut frame = vec![8];
        frame.extend(self.sides.1.to_be_bytes());
        frame.extend(self.sides.0.to_be_bytes());
        frame.push(self.components.len() as u8);
        for (id, (across, down)) in (1..).zip(self.components) {
            frame.extend([id, (across << 4) | down, 0]);
        }
        let marker = if self.scans == Scans::Progressive {
            0xc2
        } else {
            0xc0
        };
        jpeg_segment(marker, &frame)
    }

    /// One scan of `components` over the coefficients `band`, its header included.
    fn scan(
        &self,
        components: &[usize],
        band: (u8, u8),
        level: &impl Fn(usize, usize, usize) -> u8,
    ) -> Vec<u8> {
        let mut head = vec![components.len() as u8];
        for &component in components {
            head.extend([component as u8 + 1, 0x00]);
        }
        head.extend([band.0, band.1, 0]);
        let mut scan = jpeg_segment(0xda, &head);
        let mut bits = HighBits::default();
        let mut before = [128i32; 4];
        let (across, down) = self.most();
        let (width, height) = (usize::from(self.sides.0), usize::from(self.sides.1));
        let mut put_block = |component: usize, x: usize, y: usize| {
            if band.0 == 0 {
                let level = i32::from(level(component, x, y));
                bits.put_mean(level - before[component]);
                before[component] = level;
            }
            if band.1 > 0 {
                bits.put(0, 1);
            }
        };
        if let &[component] = components {
            // A scan of one component has the blocks its own samples need, row by row.
            let (h, v) = self.components[component];
            let wide = (width * usize::from(h)).div_ceil(8 * across);
            let high = (height * usize::from(v)).div_ceil(8 * down);
            for y in 0..high {
                for x in 0..wide {
                    put_block(component, x, y);
                }
            }
        } else {
            for unit_y in 0..height.div_ceil(8 * down) {
                for unit_x in 0..width.div_ceil(8 * across) {
                    for &component in components {
                        let (h, v) = self.components[component];
                        for y in 0..usize::from(v) {
                            for x in 0..usize::from(h) {
                                let x = unit_x * usize::from(h) + x;
                                let y = unit_y * usize::from(v) + y;
                                put_block(component, x, y);
                            }
                        }
                    }
                }
            }
        }
        scan.extend(bits.finish());
        scan
    }
}

/// An RGB JPEG whose blocks have the colours `color(x, y)`.
pub(crate) fn jpeg(
    sides: (u16, u16),
    scans: Scans,
    color: impl Fn(usize, usize) -> [u8; 3],
) -> Vec<u8> {
    Jpeg {
        sides,
        components: &[(1, 1); 3],
        scans,
        segments: &[ADOBE_PLAIN],
    }
    .file(|component, x, y| color(x, y)[component])
}

/// An EXIF block that names an orientation, as a JPEG's or a WebP's.
pub(crate) fn exif(orientation: u8) -> Vec<u8> {
    let mut block = b"II*\0\x08\0\0\0\x01\0".to_vec();
    block.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, orientation, 0, 0, 0]);
    block.extend([0; 4]);
    block
}

// WebP

/// How the package's writer writes a WebP's data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WebPKind {
    Lossless,
    Lossy,
}

/// A whole WebP file of `data`, 3 or 4 bytes a pixel.
pub(crate) fn webp((width, height): (u32, u32), kind: WebPKind, data: &[u8]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = image_webp::WebPEncoder::new(&mut file);
    let mut params = image_webp::EncoderParams::default();
    params.use_lossy = kind == WebPKind::Lossy;
    encoder.set_params(params);
    let has_alpha = data.len() == width as usize * height as usize * 4;
    let color = if has_alpha {
        image_webp::ColorType::Rgba8
    } else {
        image_webp::ColorType::Rgb8
    };
    encoder
        .encode(data, width, height, color)
        .expect("the package writes it");
    file
}

/// A WebP file of these chunks.
pub(crate) fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let body = webp_chunks(chunks);
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32 + 4).to_le_bytes());
    file.extend(b"WEBP");
    file.extend(body);
    file
}

pub(crate) fn webp_chunks(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (kind, data) in chunks {
        body.extend(*kind);
        body.extend((data.len() as u32).to_le_bytes());
        body.extend(*data);
        body.extend(&[0][..data.len() % 2]);
    }
    body
}

/// The data of the first chunk of this kind in a WebP file.
pub(crate) fn webp_chunk(file: &[u8], kind: &[u8; 4]) -> Vec<u8> {
    let mut rest = &file[12..];
    loop {
        let size = u32::from_le_bytes(rest[4..8].try_into().expect("4 bytes")) as usize;
        if rest.starts_with(kind) {
            return rest[8..8 + size].to_vec();
        }
        rest = &rest[8 + size + size % 2..];
    }
}

/// Bits in the coder of a lossy WebP's data (RFC 6386, section 7.3): each is written with the odds
/// of a 0, in 256ths, and costs little when it was likely.
struct OddsCoder {
    bytes: Vec<u8>,
    bottom: u32,
    range: u32,
    /// The shifts until the next byte is whole.
    left: u32,
}

impl OddsCoder {
    fn new() -> OddsCoder {
        OddsCoder {
            bytes: Vec::new(),
            bottom: 0,
            range: 255,
            left: 24,
        }
    }

    fn put(&mut self, bit: bool, zero_odds: u8) {
        let split = 1 + (((self.range - 1) * u32::from(zero_odds)) >> 8);
        if bit {
            let (bottom, carry) = self.bottom.overflowing_add(split);
            self.bottom = bottom;
            self.carry(carry);
            self.range -= split;
        } else {
            self.range = split;
        }
        while self.range < 128 {
            self.range <<= 1;
            self.carry(self.bottom >> 31 != 0);
            self.bottom <<= 1;
            self.left -= 1;
            if self.left == 0 {
                self.bytes.push((self.bottom >> 24) as u8);
                self.bottom &= 0xff_ffff;
                self.left = 8;
            }
        }
    }

    /// Adds one to the number that the bytes written so far are.
    fn carry(&mut self, carry: bool) {
        if carry {
            for byte in self.bytes.iter_mut().rev() {
                *byte = byte.wrapping_add(1);
                if *byte != 0 {
                    break;
                }
            }
        }
    }

    /// A number of `count` bits with even odds.
    fn put_number(&mut self, value: u32, count: u32) {
        for bit in (0..count).rev() {
            self.put((value >> bit) & 1 == 1, 128);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.put_number(0, 32);
        self.bytes
    }
}

/// Lossy data of `sides`: `first`, then `rest` behind it.
fn lossy_data(sides: (u32, u32), first: &[u8], rest: &[u8]) -> Vec<u8> {
    let mut data = low_24(((first.len() as u32) << 5) | 0x10).to_vec();
    data.extend([0x9d, 0x01, 0x2a]);
    data.extend((sides.0 as u16).to_le_bytes());
    data.extend((sides.1 as u16).to_le_bytes());
    data.extend(first);
    data.extend(rest);
    data
}

/// The start of a lossy picture's data, 16 by 16, in two parts, the first of which `claims` this
/// many bytes, and 40 bytes behind it.
pub(crate) fn lossy_with_claim(claims: u32) -> Vec<u8> {
    // The header's 16 bits: all are 0 but the last, which makes the parts two.
    let mut first = OddsCoder::new();
    first.put_number(1, 16);
    let rest = [&low_24(claims)[..], &[0x55; 40]].concat();
    lossy_data((16, 16), &first.finish(), &rest)
}

fn low_24(number: u32) -> [u8; 3] {
    let [a, b, c, _] = number.to_le_bytes();
    [a, b, c]
}

/// The data of an extended header.
pub(crate) fn vp8x(flags: u8, (width, height): (u32, u32)) -> Vec<u8> {
    let mut data = vec![flags, 0, 0, 0];
    data.extend(low_24(width - 1));
    data.extend(low_24(height - 1));
    data
}

/// The data of an animation's frame at `place` with `sides`, holding these chunks.
pub(crate) fn anmf(place: (u32, u32), sides: (u32, u32), chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut data = Vec::new();
    for number in [place.0 / 2, place.1 / 2, sides.0 - 1, sides.1 - 1, 100] {
        data.extend(low_24(number));
    }
    data.push(0);
    data.extend(webp_chunks(chunks));
    data
}

/// The start of lossless data: its mark and the sides.
pub(crate) fn lossless_head((width, height): (u32, u32), has_alpha: bool) -> LowBits {
    let mut bits = LowBits::default();
    bits.put(0x2f, 8);
    bits.put(width - 1, 14);
    bits.put(height - 1, 14);
    bits.put(has_alpha.into(), 1);
    bits.put(0, 3);
    bits
}

/// The order in which a lossless WebP writes the lengths of its code for lengths.
const WEBP_LENGTH_ORDER: [u32; 19] = [
    17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
];

/// A prefix code of one symbol, at most 255.
pub(crate) fn put_single_code(bits: &mut LowBits, symbol: u32) {
    bits.put(1, 1);
    bits.put(0, 1);
    bits.put(1, 1);
    bits.put(symbol, 8);
}

/// A prefix code of two symbols of 1 bit, each at most 255, written in this order.
pub(crate) fn put_code_of_two(bits: &mut LowBits, first: u32, second: u32) {
    bits.put(0b111, 3);
    bits.put(first, 8);
    bits.put(second, 8);
}

/// A prefix code in which symbol 0 has 1 bit, symbol 1 has 2, and so on up to `longest` bits, which
/// two symbols have. It makes the largest tables for its few bytes.
pub(crate) fn put_deep_code(bits: &mut LowBits, longest: u32) {
    bits.put(0, 1);
    // The code for lengths: 16 lengths of 4 bits each, for the lengths 0 to 15.
    bits.put(15, 4);
    for place in WEBP_LENGTH_ORDER {
        bits.put(if place < 16 { 4 } else { 0 }, 3);
    }
    // Only the first `longest + 1` symbols are written: the count less 2, in 8 bits.
    bits.put(1, 1);
    bits.put(3, 3);
    bits.put(longest - 1, 8);
    for length in 1..=longest {
        bits.put_code(length, 4);
    }
    bits.put_code(longest, 4);
}

/// Lossless data of `sides` that names `groups` groups of codes, whose codes `put_code` writes, and
/// whose pixels all come from the last group.
pub(crate) fn lossless_with_groups(
    sides: (u32, u32),
    groups: u32,
    put_code: impl Fn(&mut LowBits),
) -> Vec<u8> {
    let mut bits = lossless_head(sides, true);
    // No transform, no colour cache, and a picture of groups with blocks of 512 pixels.
    bits.put(0, 1);
    bits.put(0, 1);
    bits.put(1, 1);
    bits.put(7, 3);
    // That picture: no cache, and every pixel the last group's number in red and green.
    let last = groups - 1;
    bits.put(0, 1);
    put_single_code(&mut bits, last & 0xff);
    put_single_code(&mut bits, last >> 8);
    for _ in 0..3 {
        put_single_code(&mut bits, 0);
    }
    for _ in 1..groups {
        for _ in 0..5 {
            put_code(&mut bits);
        }
    }
    // The last group: opaque pixels of one colour, which take no bits.
    for symbol in [20, 10, 30, 255, 0] {
        put_single_code(&mut bits, symbol);
    }
    bits.bytes
}

/// Lossless data of one pixel that names 1 group of codes to a reader that gives the bit 0 to the
/// symbol written first, as `image-webp` 0.2.5 does, and 65,536 to one that gives it to the smaller
/// symbol, as the format says. All of them are there.
pub(crate) fn lossless_with_groups_in_doubt() -> Vec<u8> {
    let mut bits = lossless_head((1, 1), true);
    // No transform, no colour cache, a picture of groups with blocks of 512 pixels and no cache.
    bits.put(0b100, 3);
    bits.put(7, 3);
    bits.put(0, 1);
    for _ in 0..2 {
        put_code_of_two(&mut bits, 255, 0);
    }
    for _ in 0..3 {
        put_single_code(&mut bits, 0);
    }
    // Its one pixel, in green and red.
    bits.put(0b11, 2);
    for _ in 0..65_536 * 5 {
        put_deep_code(&mut bits, 10);
    }
    bits.bytes
}

/// Lossless data of one pixel with a code that names one symbol twice. It takes a bit in
/// `image-webp` 0.2.5, which then finds 6 groups of codes, and none in a reader that takes the two
/// for one, which finds 65,286. All of them are there.
pub(crate) fn lossless_with_a_doubled_symbol() -> Vec<u8> {
    let mut bits = lossless_head((1, 1), true);
    bits.put(0b100, 3);
    bits.put(7, 3);
    bits.put(0, 1);
    // Green is 5 twice, and red 0 or 255.
    put_code_of_two(&mut bits, 5, 5);
    put_code_of_two(&mut bits, 0, 255);
    for _ in 0..3 {
        put_single_code(&mut bits, 0);
    }
    bits.put(1, 1);
    // The first bit of a code is 0, which is the red of a reader that spent the 1 on green.
    for _ in 0..65_286 * 5 {
        put_deep_code(&mut bits, 10);
    }
    bits.bytes
}

/// A prefix code that was written: its symbols, each with its bits, highest first, and their count.
struct PrefixCode(Vec<(u32, u32, u32)>);

impl PrefixCode {
    /// Writes a code of `symbols` out of an alphabet of `alphabet`, in one of the ways there are,
    /// with lengths of at most `longest` that come from `random`.
    fn put(
        bits: &mut LowBits,
        random: &mut Random,
        symbols: &[u32],
        alphabet: usize,
        longest: u32,
    ) -> PrefixCode {
        if let &[symbol] = symbols {
            put_single_code(bits, symbol);
            return PrefixCode(vec![(symbol, 0, 0)]);
        }
        if let &[first, second] = symbols
            && first.max(second) < 256
            && random.below(3) > 0
        {
            put_code_of_two(bits, first, second);
            // As `image-webp` 0.2.5 reads it.
            return PrefixCode(vec![(first, 0, 1), (second, 1, 1)]);
        }
        // Bits are given out by splitting one string of them again and again, often the last one,
        // so some come out long.
        let mut lengths = vec![0];
        while lengths.len() < symbols.len() {
            let place = if random.below(2) == 0 {
                lengths.len() - 1
            } else {
                random.below(lengths.len() as u32) as usize
            };
            if lengths[place] < longest {
                lengths[place] += 1;
                lengths.push(lengths[place]);
            }
        }
        let mut by_length: Vec<(u32, u32)> = lengths.into_iter().zip(symbols.to_vec()).collect();
        by_length.sort_unstable();
        let mut of_symbols = vec![0; alphabet];
        let (mut code, mut before) = (0, 0);
        let mut written = Vec::new();
        for (length, symbol) in by_length {
            of_symbols[symbol as usize] = length;
            code <<= length - before;
            written.push((symbol, code, length));
            code += 1;
            before = length;
        }
        put_lengths(bits, random, &of_symbols);
        PrefixCode(written)
    }

    /// Writes one of the symbols and answers it.
    fn put_any(&self, bits: &mut LowBits, random: &mut Random) -> u32 {
        let (symbol, code, length) = self.0[random.below(self.0.len() as u32) as usize];
        bits.put_code(code, length);
        symbol
    }

    /// The bytes of the package's table for a code of at most 10 bits: 2 for each string of as many
    /// bits as the longest has, and none for a code of one symbol.
    fn table_bytes(&self) -> u64 {
        match self.0.iter().map(|&(_, _, length)| length).max() {
            None | Some(0) => 0,
            Some(longest) => 2 << longest,
        }
    }
}

/// Writes a code by the length of each symbol, with the signs for repeated lengths and for zeros
/// now and then, and sometimes with the count of the signs in place of the zeros at the end.
fn put_lengths(bits: &mut LowBits, random: &mut Random, lengths: &[u32]) {
    let end = if random.below(2) == 0 {
        lengths.len()
    } else {
        let last = lengths.iter().rposition(|&length| length > 0);
        last.expect("a symbol") + 1
    };
    // Each sign with its extra bits and their count.
    let mut signs = Vec::new();
    let (mut at, mut previous) = (0, 8);
    while at < end {
        let length = lengths[at];
        let run = lengths[at..end].iter().take_while(|&&of| of == length);
        let run = run.count() as u32;
        let (sign, covered) = match (length, random.below(4)) {
            (0, 1..) if run >= 11 => ((18, run.min(138) - 11, 7), run.min(138)),
            (0, 1..) if run >= 3 => ((17, run.min(10) - 3, 3), run.min(10)),
            (_, 1..) if run >= 3 && length == previous => ((16, run.min(6) - 3, 2), run.min(6)),
            _ => ((length, 0, 0), 1),
        };
        if length > 0 {
            previous = length;
        }
        signs.push(sign);
        at += covered as usize;
    }
    // The code for the signs: 4 bits for the first 13, 5 for the other 6.
    bits.put(0, 1);
    bits.put(15, 4);
    for sign in WEBP_LENGTH_ORDER {
        bits.put(if sign < 13 { 4 } else { 5 }, 3);
    }
    if end == lengths.len() {
        bits.put(0, 1);
    } else {
        let count = signs.len() as u32 - 2;
        bits.put(1, 1);
        bits.put(4, 3);
        bits.put(count, 10);
    }
    for (sign, extra, count) in signs {
        if sign < 13 {
            bits.put_code(sign, 4);
        } else {
            bits.put_code(26 + sign - 13, 5);
        }
        bits.put(extra, count);
    }
}

/// Writes one of the pictures inside a lossless one: random pixels with a red below `reds`, runs
/// copied from before, and colours out of a cache. Answers how many runs were copied. With
/// `is_outer` it is written as the picture of a file of its own.
fn put_small_picture(
    bits: &mut LowBits,
    random: &mut Random,
    (width, height): (u32, u32),
    reds: u32,
    is_outer: bool,
) -> u32 {
    let cache_bits = random.below(7);
    bits.put(u32::from(cache_bits > 0), 1);
    let cached = if cache_bits > 0 {
        bits.put(cache_bits, 4);
        1 << cache_bits
    } else {
        0
    };
    if is_outer {
        // One group of codes.
        bits.put(0, 1);
    }
    let literals = 1 + random.below(12);
    let mut greens = random.some_of(0..256, literals);
    let lengths = random.below(4);
    greens.extend(random.some_of(256..266, lengths));
    let colors = random.below(cached.min(6) + 1);
    greens.extend(random.some_of(280..280 + cached.max(1), colors));
    let green = PrefixCode::put(bits, random, &greens, 280 + cached as usize, 15);
    let put_code = |bits: &mut LowBits, random: &mut Random, end: u32, alphabet: usize| {
        let count = 1 + random.below(end.min(6));
        let symbols = random.some_of(0..end, count);
        PrefixCode::put(bits, random, &symbols, alphabet, 15)
    };
    let red = put_code(bits, random, reds, 256);
    let blue = put_code(bits, random, 256, 256);
    let alpha = put_code(bits, random, 256, 256);
    let distance = put_code(bits, random, 16, 40);
    // The number that a symbol of the lengths and the distances starts.
    let put_number = |bits: &mut LowBits, random: &mut Random, symbol: u32| {
        if symbol < 4 {
            return symbol + 1;
        }
        let count = (symbol - 2) >> 1;
        let extra = random.below(1 << count);
        bits.put(extra, count);
        ((2 + (symbol & 1)) << count) + extra + 1
    };
    let (mut written, mut copies) = (0, 0);
    while written < width * height {
        let left = width * height - written;
        // The furthest that a distance here can reach: 7 rows and 8 pixels, or 136 pixels.
        let can_copy = written >= 8 * width.max(17) && left >= 32;
        let (symbol, code, length) = green.0[random.below(green.0.len() as u32) as usize];
        if (256..280).contains(&symbol) && !can_copy {
            continue;
        }
        bits.put_code(code, length);
        written += 1;
        if symbol < 256 {
            for code in [&red, &blue, &alpha] {
                code.put_any(bits, random);
            }
        } else if symbol < 280 {
            written += put_number(bits, random, symbol - 256) - 1;
            let place = distance.put_any(bits, random);
            put_number(bits, random, place);
            copies += 1;
        }
    }
    copies
}

/// A lossless picture that uses everything the form has, by chance.
pub(crate) struct RandomLossless {
    pub(crate) sides: (u32, u32),
    pub(crate) data: Vec<u8>,
    /// What `image-webp` 0.2.5 keeps for it beside its pixels.
    pub(crate) kept_bytes: u64,
    /// The runs copied inside its small pictures.
    pub(crate) copies: u32,
    /// Whether a palette packs several of its pixels in one.
    pub(crate) is_packed: bool,
}

impl RandomLossless {
    pub(crate) fn new(seed: u32) -> RandomLossless {
        let mut random = Random::new(seed);
        let sides = (100 + random.below(150), 60 + random.below(60));
        let mut bits = lossless_head(sides, true);
        let (mut width, height) = sides;
        let (mut kept_bytes, mut copies, mut is_packed) = (0, 0, false);
        let transforms = random.below(5);
        for kind in random.some_of(0..4, transforms) {
            bits.put(1, 1);
            bits.put(kind, 2);
            // A predictor or a colour factor for each block; green taken from the others, which has
            // no data; or a palette.
            if kind < 2 {
                let blocks = put_blocks(&mut bits, &mut random, (width, height));
                kept_bytes += u64::from(blocks.0 * blocks.1) * 4;
                copies += put_small_picture(&mut bits, &mut random, blocks, 256, false);
            } else if kind == 3 {
                let colors = [2, 4, 16, 200][random.below(4) as usize] - random.below(2);
                bits.put(colors - 1, 8);
                kept_bytes += u64::from(colors) * 4;
                put_small_picture(&mut bits, &mut random, (colors, 1), 256, false);
                let packed = match colors {
                    1 | 2 => 8,
                    3 | 4 => 4,
                    15 | 16 => 2,
                    _ => 1,
                };
                is_packed |= packed > 1;
                width = width.div_ceil(packed);
            }
        }
        bits.put(0, 1);
        let cache_bits = random.below(12);
        bits.put(u32::from(cache_bits > 0), 1);
        let mut cached = 0u32;
        if cache_bits > 0 {
            bits.put(cache_bits, 4);
            cached = 1 << cache_bits;
            kept_bytes += 4 * u64::from(cached);
        }
        let mut groups = 1;
        let has_groups = random.below(4) > 0;
        bits.put(has_groups.into(), 1);
        if has_groups {
            let blocks = put_blocks(&mut bits, &mut random, (width, height));
            kept_bytes += u64::from(blocks.0 * blocks.1) * 6;
            groups = groups_of_picture(random.clone(), blocks);
            copies += put_small_picture(&mut bits, &mut random, blocks, 2, false);
        }
        for _ in 0..groups {
            // The list of groups, which grows by doubling: 5 codes of 56 bytes each.
            kept_bytes += 3 * 5 * 56;
            for alphabet in [280 + cached as usize, 256, 256, 256, 40] {
                let count = 1 + random.below(12);
                let symbols = random.some_of(0..alphabet.min(256) as u32, count);
                let code = PrefixCode::put(&mut bits, &mut random, &symbols, alphabet, 10);
                kept_bytes += code.table_bytes();
            }
        }
        // Those codes have only pixels, of at most 40 bits each, and any bits are some of them.
        let mut data = bits.bytes;
        data.extend(noise((sides.0 * sides.1 * 5) as usize));
        RandomLossless {
            sides,
            data,
            kept_bytes,
            copies,
            is_packed,
        }
    }
}

/// Writes a size of blocks and answers how many a picture of `sides` has, across and down.
fn put_blocks(bits: &mut LowBits, random: &mut Random, sides: (u32, u32)) -> (u32, u32) {
    let shift = random.below(3);
    bits.put(shift, 3);
    let blocks = |side: u32| side.div_ceil(4 << shift);
    (blocks(sides.0), blocks(sides.1))
}

/// The groups that the small picture `random` leads to names: the package's own answer, from the
/// picture written as a file of its own.
fn groups_of_picture(mut random: Random, sides: (u32, u32)) -> u32 {
    let mut bits = lossless_head(sides, true);
    bits.put(0, 1);
    put_small_picture(&mut bits, &mut random, sides, 2, true);
    let file = riff(&[(b"VP8L", &bits.bytes)]);
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(file)).expect("a head");
    let mut pixels = vec![0; decoder.output_buffer_size().expect("small")];
    decoder
        .read_image(&mut pixels)
        .expect("the package reads it");
    let (pixels, _) = pixels.as_chunks::<4>();
    let groups = pixels
        .iter()
        .map(|&[red, green, _, _]| u16::from_be_bytes([red, green]));
    u32::from(groups.max().expect("a pixel")) + 1
}

/// The numbers a lossy WebP's coefficients are made of, for [`costly_lossy`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Coefficients {
    /// Each is a 0 that has to be read, and takes next to no data.
    Zero,
    /// Each is a 1 or a -1, about a bit of data.
    One,
    /// Each is of the largest kind, with extra bits that are all 0: 19 readings for 7 bits of data.
    Largest,
}

/// Where the odds that new odds follow are not 255 in 256 (RFC 6386, section 13.4), in the order
/// they are read: how many of the others come before, and the odds.
#[rustfmt::skip]
const UPDATE_ODDS: [(u8, u8); 158] = [
    (33, 176), (0, 246), (9, 223), (0, 241), (0, 252), (8, 249), (0, 253), (0, 253),
    (9, 244), (0, 252), (8, 234), (0, 254), (0, 254), (8, 253), (11, 246), (0, 254),
    (8, 239), (0, 253), (0, 254), (8, 254), (1, 254), (9, 248), (0, 254), (8, 251),
    (1, 254), (20, 253), (0, 254), (8, 251), (0, 254), (0, 254), (8, 254), (1, 254),
    (9, 254), (0, 253), (1, 254), (6, 250), (1, 254), (1, 254), (6, 254), (43, 217),
    (10, 225), (0, 252), (0, 241), (0, 253), (2, 254), (4, 234), (0, 250), (0, 241),
    (0, 250), (0, 253), (1, 253), (0, 254), (4, 254), (9, 223), (0, 254), (0, 254),
    (8, 238), (0, 253), (0, 254), (0, 254), (8, 248), (0, 254), (8, 249), (0, 254),
    (21, 253), (9, 247), (0, 254), (21, 253), (0, 254), (8, 252), (22, 254), (0, 254),
    (8, 253), (22, 254), (0, 253), (8, 250), (10, 254), (43, 186), (0, 251), (0, 250),
    (8, 234), (0, 251), (0, 244), (0, 254), (7, 251), (0, 251), (0, 243), (0, 253),
    (0, 254), (1, 254), (5, 253), (0, 254), (8, 236), (0, 253), (0, 254), (8, 251),
    (0, 253), (0, 253), (0, 254), (0, 254), (7, 254), (0, 254), (8, 254), (0, 254),
    (0, 254), (20, 254), (9, 254), (0, 254), (9, 254), (21, 254), (120, 248), (10, 250),
    (0, 254), (0, 252), (0, 254), (7, 248), (0, 254), (0, 249), (0, 253), (8, 253),
    (0, 253), (8, 246), (0, 253), (0, 253), (8, 252), (0, 254), (0, 251), (0, 254),
    (0, 254), (7, 254), (0, 252), (8, 248), (0, 254), (0, 253), (8, 253), (1, 254),
    (0, 254), (8, 251), (0, 254), (8, 245), (0, 251), (0, 254), (8, 253), (0, 253),
    (0, 254), (9, 251), (0, 253), (8, 252), (0, 253), (0, 254), (9, 254), (10, 252),
    (9, 249), (1, 254), (10, 254), (10, 253), (8, 250), (32, 254),
];

/// The odds on the way to the prediction "horizontal, down" of 4 by 4 pixels, by whether the blocks
/// above and to the left have it too or are at the edge (RFC 6386, section 11.5).
const HORIZONTAL_DOWN: [[[u8; 7]; 2]; 2] = [
    [
        [231, 120, 48, 89, 120, 152, 112],
        [63, 20, 8, 114, 12, 9, 226],
    ],
    [[164, 50, 31, 137, 25, 35, 218], [18, 11, 7, 63, 4, 4, 246]],
];

/// A lossy WebP that takes its reader as long as its pixels and its data can: a prediction for each
/// 4 by 4 pixels, the strongest filter on each edge, and every coefficient there.
pub(crate) fn costly_lossy(sides: (u32, u32), coefficients: Coefficients) -> Vec<u8> {
    let (wide, high) = (sides.0.div_ceil(16), sides.1.div_ceil(16));
    let mut head = OddsCoder::new();
    // Colour space, clamp, segments and the kind of filter are 0; the filter's strength is 63 and
    // its sharpness 0; no change to it, and one part. The largest quantiser, with no change to it.
    for (value, count) in [
        (0, 4),
        (63, 6),
        (0, 3),
        (0, 1),
        (0, 2),
        (127, 7),
        (0, 5),
        (0, 1),
    ] {
        head.put_number(value, count);
    }
    // New odds for each of the 11 steps to a coefficient's kind, which make its own way likely.
    let ones = match coefficients {
        Coefficients::Zero => 1,
        Coefficients::One => 2,
        Coefficients::Largest => 11,
    };
    let mut update_odds = Vec::new();
    for (others, odds) in UPDATE_ODDS {
        update_odds.resize(update_odds.len() + usize::from(others), 255);
        update_odds.push(odds);
    }
    update_odds.resize(4 * 8 * 3 * 11, 255);
    for (place, odds) in update_odds.into_iter().enumerate() {
        head.put(true, odds);
        head.put_number(if place % 11 < ones { 1 } else { 255 }, 8);
    }
    // No block is without coefficients.
    head.put_number(0, 1);
    for y in 0..high {
        for x in 0..wide {
            head.put(false, 145);
            for place in 0..16 {
                let above = usize::from(y > 0 || place >= 4);
                let before = usize::from(x > 0 || place % 4 > 0);
                for (step, odds) in HORIZONTAL_DOWN[above][before].into_iter().enumerate() {
                    head.put(step < 6, odds);
                }
            }
            // The colours follow the change from the pixels above and before.
            for odds in [142, 114, 183] {
                head.put(true, odds);
            }
        }
    }
    let mut data = OddsCoder::new();
    let mut random = Random::new(1);
    // 24 blocks of 16 coefficients for each 16 by 16 pixels.
    for _ in 0..wide * high * 24 {
        for place in 0..16 {
            match coefficients {
                Coefficients::Zero => {
                    if place == 0 {
                        data.put(true, 1);
                    }
                    data.put(false, 255);
                    continue;
                }
                Coefficients::One => {
                    data.put(true, 1);
                    data.put(true, 1);
                    data.put(false, 255);
                }
                Coefficients::Largest => {
                    for _ in 0..7 {
                        data.put(true, 1);
                    }
                    for odds in [254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129] {
                        data.put(false, odds);
                    }
                }
            }
            data.put(random.below(2) == 1, 128);
        }
    }
    let data = lossy_data(sides, &head.finish(), &data.finish());
    riff(&[(b"VP8 ", &data)])
}

// GIF

/// A frame for [`gif`]: palette numbers at a place on the screen.
#[derive(Clone, Copy)]
pub(crate) struct GifFrame<'a> {
    pub(crate) place: (u16, u16),
    pub(crate) sides: (u16, u16),
    pub(crate) numbers: &'a [u8],
    pub(crate) transparent: Option<u8>,
    pub(crate) interlaced: bool,
}

/// A GIF with a palette for the whole file.
pub(crate) fn gif(screen: (u16, u16), palette: &[u8], frames: &[GifFrame<'_>]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder =
        ::gif::Encoder::new(&mut file, screen.0, screen.1, palette).expect("a palette");
    for frame in frames {
        let numbers: Vec<u8> = if frame.interlaced {
            interlaced_order(frame.sides.1.into())
                .flat_map(|row| {
                    let width = usize::from(frame.sides.0);
                    frame.numbers[row * width..(row + 1) * width]
                        .iter()
                        .copied()
                })
                .collect()
        } else {
            frame.numbers.to_vec()
        };
        let mut written = ::gif::Frame::from_indexed_pixels(
            frame.sides.0,
            frame.sides.1,
            numbers,
            frame.transparent,
        );
        (written.left, written.top) = frame.place;
        written.interlaced = frame.interlaced;
        encoder.write_frame(&written).expect("a whole frame");
    }
    drop(encoder);
    file
}

/// The rows of an interlaced GIF frame in the order they are stored.
fn interlaced_order(height: usize) -> impl Iterator<Item = usize> {
    [(0, 8), (4, 8), (2, 4), (1, 2)]
        .into_iter()
        .flat_map(move |(first, step)| (first..height).step_by(step))
}

// Test pictures

/// Numbers that look random and are the same in every run.
#[derive(Clone)]
pub(crate) struct Random(u32);

impl Random {
    pub(crate) fn new(seed: u32) -> Random {
        Random(seed.wrapping_mul(0x9e37_79b9) | 1)
    }

    /// The next 24 bits.
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 >> 8
    }

    fn below(&mut self, end: u32) -> u32 {
        self.next() % end
    }

    /// `count` different numbers of a range that has at least as many.
    fn some_of(&mut self, range: std::ops::Range<u32>, count: u32) -> Vec<u32> {
        let mut chosen = Vec::new();
        while chosen.len() < count as usize {
            let number = range.start + self.below(range.end - range.start);
            if !chosen.contains(&number) {
                chosen.push(number);
            }
        }
        chosen
    }
}

/// Levels that look random and are the same in every run.
pub(crate) fn noise(count: usize) -> Vec<u8> {
    let mut random = Random(0x2545_f491);
    (0..count).map(|_| (random.next() >> 16) as u8).collect()
}
