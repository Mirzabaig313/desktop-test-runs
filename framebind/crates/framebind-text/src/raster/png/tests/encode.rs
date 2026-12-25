//! A PNG writer for the tests, written apart from the decoder (its own CRC-32, Adler-32 and
//! Huffman codes), so a test of the decoder does not check the decoder against itself. It
//! writes stored, fixed Huffman and dynamic Huffman blocks, any of the five row filters per row,
//! and any colour type and bit depth, and can split the data over several `IDAT` chunks.

/// How the image data is compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Deflate {
    /// Stored blocks (no compression), split at 65,535 bytes.
    Stored,
    /// One block with the fixed Huffman codes, with matches at the pixel and row distances.
    Fixed,
    /// One block with Huffman codes of its own, sent in the block's header, and the same
    /// matches.
    Dynamic,
}

/// An image to write. `rows` holds `h` rows of packed samples (`pitch` bytes each, no filter
/// byte); the writer adds the filter byte of `filters[row % filters.len()]` to each.
pub(crate) struct Spec<'a> {
    pub w: u32,
    pub h: u32,
    pub color_type: u8,
    pub depth: u8,
    pub rows: &'a [u8],
    pub filters: &'a [u8],
    pub deflate: Deflate,
    /// How many `IDAT` chunks the zlib stream is split over (at least 1).
    pub idat_chunks: usize,
    pub palette: &'a [[u8; 3]],
    pub trns: &'a [u8],
}

impl Spec<'_> {
    /// Bytes per row of packed samples.
    pub(crate) fn pitch(&self) -> usize {
        (self.w as usize * channels(self.color_type) * usize::from(self.depth)).div_ceil(8)
    }

    /// Bytes per complete pixel, at least 1: the distance the filters look back.
    fn filter_step(&self) -> usize {
        (channels(self.color_type) * usize::from(self.depth)).div_ceil(8)
    }
}

/// Samples per pixel of a colour type.
pub(crate) fn channels(color_type: u8) -> usize {
    match color_type {
        2 => 3,
        4 => 2,
        6 => 4,
        _ => 1,
    }
}

/// The PNG file of `spec`.
pub(crate) fn png(spec: &Spec<'_>) -> Vec<u8> {
    let mut file = SIGNATURE.to_vec();
    file.extend(chunk(
        b"IHDR",
        &ihdr(spec.w, spec.h, spec.depth, spec.color_type, 0),
    ));
    if !spec.palette.is_empty() {
        let plte: Vec<u8> = spec.palette.iter().flatten().copied().collect();
        file.extend(chunk(b"PLTE", &plte));
    }
    if !spec.trns.is_empty() {
        file.extend(chunk(b"tRNS", spec.trns));
    }
    let stream = zlib(&filtered(spec), spec.deflate);
    let parts = spec.idat_chunks.max(1);
    let size = stream.len().div_ceil(parts).max(1);
    for part in stream.chunks(size) {
        file.extend(chunk(b"IDAT", part));
    }
    file.extend(chunk(b"IEND", &[]));
    file
}

/// The PNG signature.
pub(crate) const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// An `IHDR` chunk's 13 bytes: compression 0, filter method 0.
pub(crate) fn ihdr(w: u32, h: u32, depth: u8, color_type: u8, interlace: u8) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend(w.to_be_bytes());
    data.extend(h.to_be_bytes());
    data.extend([depth, color_type, 0, 0, interlace]);
    data
}

/// One chunk: length, type, data and the CRC-32 of type and data.
pub(crate) fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    let mut typed = kind.to_vec();
    typed.extend(data);
    out.extend(&typed);
    out.extend(crc32(&typed).to_be_bytes());
    out
}

/// CRC-32 (ISO 3309, the PNG polynomial), bit by bit.
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Adler-32 of `bytes`.
pub(crate) fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

/// Each row of `spec` with its filter byte, filtered.
pub(crate) fn filtered(spec: &Spec<'_>) -> Vec<u8> {
    let pitch = spec.pitch();
    let step = spec.filter_step();
    assert_eq!(
        spec.rows.len(),
        pitch * spec.h as usize,
        "rows of the spec's size"
    );
    let mut out = Vec::new();
    let zero = vec![0u8; pitch];
    for (r, row) in spec.rows.chunks(pitch.max(1)).enumerate() {
        let prev = if r == 0 {
            &zero[..]
        } else {
            &spec.rows[(r - 1) * pitch..r * pitch]
        };
        let kind = spec.filters[r % spec.filters.len()];
        out.push(kind);
        for x in 0..pitch {
            let a = if x >= step { row[x - step] } else { 0 };
            let b = prev[x];
            let c = if x >= step { prev[x - step] } else { 0 };
            let predicted = match kind {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                _ => paeth(a, b, c),
            };
            out.push(row[x].wrapping_sub(predicted));
        }
    }
    out
}

/// The Paeth predictor, as the PNG specification writes it.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = (
        (p - i16::from(a)).abs(),
        (p - i16::from(b)).abs(),
        (p - i16::from(c)).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// A zlib stream (32 KiB window, no dictionary) of `raw`, compressed as `mode` says, with its
/// Adler-32.
pub(crate) fn zlib(raw: &[u8], mode: Deflate) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    match mode {
        Deflate::Stored => stored(raw, &mut out),
        Deflate::Fixed | Deflate::Dynamic => {
            let mut bits = BitWriter::default();
            huffman_block(raw, mode == Deflate::Dynamic, &mut bits);
            out.extend(bits.finish());
        }
    }
    out.extend(adler32(raw).to_be_bytes());
    out
}

/// Stored blocks of at most 65,535 bytes; an empty input is one empty final block.
fn stored(raw: &[u8], out: &mut Vec<u8>) {
    let blocks: Vec<&[u8]> = if raw.is_empty() {
        vec![&[]]
    } else {
        raw.chunks(65_535).collect()
    };
    for (i, block) in blocks.iter().enumerate() {
        out.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(*block);
    }
}

/// Bits written from the least significant bit of each byte up, as DEFLATE packs them.
#[derive(Default)]
pub(crate) struct BitWriter {
    bytes: Vec<u8>,
    bit: u32,
}

impl BitWriter {
    /// The `count` low bits of `value`, low bit first.
    pub(crate) fn bits(&mut self, value: u32, count: u32) {
        for i in 0..count {
            if self.bit == 0 {
                self.bytes.push(0);
            }
            let last = self.bytes.len() - 1;
            self.bytes[last] |= (((value >> i) & 1) as u8) << self.bit;
            self.bit = (self.bit + 1) % 8;
        }
    }

    /// A Huffman code of `len` bits, its first bit the code's most significant.
    pub(crate) fn code(&mut self, code: u32, len: u32) {
        for i in (0..len).rev() {
            self.bits((code >> i) & 1, 1);
        }
    }

    pub(crate) fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// The first length of each length symbol 257 to 285, and its extra bits.
pub(super) const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
pub(super) const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
/// The first distance of each distance symbol 0 to 29, and its extra bits.
pub(super) const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
pub(super) const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// A literal byte, or a match of `len` bytes `dist` back.
#[derive(Clone, Copy)]
enum Token {
    Literal(u8),
    Match { len: usize, dist: usize },
}

/// Greedy matches at distances 1 to 4 and 64 to 1,100 (a pixel back, a row back), at most
/// 258 bytes, else literals.
fn tokens(raw: &[u8]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let mut best = (0, 0);
        for dist in (1..=4).chain((64..=1100).step_by(1)) {
            if dist > i {
                break;
            }
            let mut len = 0;
            while len < 258 && i + len < raw.len() && raw[i + len] == raw[i + len - dist] {
                len += 1;
            }
            if len > best.0 {
                best = (len, dist);
            }
        }
        if best.0 >= 3 {
            out.push(Token::Match {
                len: best.0,
                dist: best.1,
            });
            i += best.0;
        } else {
            out.push(Token::Literal(raw[i]));
            i += 1;
        }
    }
    out
}

/// Canonical codes (RFC 1951, 3.2.2) of `lengths`.
pub(crate) fn canonical(lengths: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 16];
    for &l in lengths {
        count[usize::from(l)] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[usize::from(l)];
            next[usize::from(l)] += 1;
            c
        })
        .collect()
}

/// The fixed literal and length code lengths (RFC 1951, 3.2.6) and the 30 distance codes of 5
/// bits.
fn fixed_lengths() -> (Vec<u8>, Vec<u8>) {
    let mut lit = vec![8u8; 288];
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    (lit, vec![5; 30])
}

/// Complete codes of the dynamic block's own: symbols 0 to 225 of 8 bits and 226 to 285 of 9
/// (226/256 + 60/512 = 1), and distances 0 and 1 of 4 bits and 2 to 29 of 5 (2/16 + 28/32 = 1).
fn dynamic_lengths() -> (Vec<u8>, Vec<u8>) {
    let mut lit = vec![8u8; 286];
    lit[226..].fill(9);
    let mut dist = vec![5u8; 30];
    dist[..2].fill(4);
    (lit, dist)
}

/// One final block of `raw` in Huffman codes: the fixed ones, or with `dynamic` the codes of
/// [`dynamic_lengths`] sent in the header.
fn huffman_block(raw: &[u8], dynamic: bool, bits: &mut BitWriter) {
    let (lit, dist) = if dynamic {
        dynamic_lengths()
    } else {
        fixed_lengths()
    };
    bits.bits(1, 1);
    if dynamic {
        bits.bits(2, 2);
        dynamic_header(&lit, &dist, bits);
    } else {
        bits.bits(1, 2);
    }
    let (lit_codes, dist_codes) = (canonical(&lit), canonical(&dist));
    let emit = |sym: usize, bits: &mut BitWriter| {
        bits.code(lit_codes[sym], u32::from(lit[sym]));
    };
    for token in tokens(raw) {
        match token {
            Token::Literal(b) => emit(usize::from(b), bits),
            Token::Match { len, dist: d } => {
                let li = LENGTH_BASE
                    .iter()
                    .rposition(|&b| usize::from(b) <= len)
                    .expect("3+");
                emit(257 + li, bits);
                bits.bits(
                    (len - usize::from(LENGTH_BASE[li])) as u32,
                    u32::from(LENGTH_EXTRA[li]),
                );
                let di = DIST_BASE
                    .iter()
                    .rposition(|&b| usize::from(b) <= d)
                    .expect("1+");
                bits.code(dist_codes[di], u32::from(dist[di]));
                bits.bits(
                    (d - usize::from(DIST_BASE[di])) as u32,
                    u32::from(DIST_EXTRA[di]),
                );
            }
        }
    }
    emit(256, bits);
}

/// The order the code length code's lengths are sent in (RFC 1951, 3.2.7).
pub(crate) const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// A dynamic block's header for `lit` (257 to 286 lengths) and `dist` (1 to 30): the lengths
/// run-length coded with symbol 16 (repeat the previous 3 to 6 times), in a code length code of
/// 2 bits for 4, 5 and 8 and 3 bits for 9 and 16.
fn dynamic_header(lit: &[u8], dist: &[u8], bits: &mut BitWriter) {
    let mut cl = [0u8; 19];
    for (sym, len) in [(4, 2), (5, 2), (8, 2), (9, 3), (16, 3)] {
        cl[sym] = len;
    }
    let cl_codes = canonical(&cl);
    bits.bits((lit.len() - 257) as u32, 5);
    bits.bits((dist.len() - 1) as u32, 5);
    bits.bits(19 - 4, 4);
    for &sym in &CODE_LENGTH_ORDER {
        bits.bits(u32::from(cl[sym]), 3);
    }
    let all: Vec<u8> = lit.iter().chain(dist).copied().collect();
    let mut i = 0;
    while i < all.len() {
        bits.code(
            cl_codes[usize::from(all[i])],
            u32::from(cl[usize::from(all[i])]),
        );
        let mut run = 0;
        while run < 6 && i + 1 + run < all.len() && all[i + 1 + run] == all[i] {
            run += 1;
        }
        if run >= 3 {
            bits.code(cl_codes[16], u32::from(cl[16]));
            bits.bits((run - 3) as u32, 2);
            i += 1 + run;
        } else {
            i += 1;
        }
    }
}
