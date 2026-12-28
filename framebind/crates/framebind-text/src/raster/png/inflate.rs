//! Inflates the zlib stream of a PNG's image data (RFC 1950 and RFC 1951).
//!
//! The header fixes the output's size, and the inflater stops at the first byte past it. The input,
//! the output and the bounded count of blocks bound the work.

use std::sync::OnceLock;

use super::chunks::ImageData;

use super::huffman::{
    CODE_LENGTH_TABLE, DISTANCE_TABLE, END, Entry, Gaps, Huffman, KIND, LITERAL, LITERAL_TABLE,
    MATCH, MAX_SYMBOLS, Meaning, PAIR, UNUSED, entry, extra, value,
};
use super::{Checksums, PngError};
use crate::raster::work::Work;

/// Building the codes of one dynamic block, in units of [`crate::raster::work`].
const DYNAMIC_BLOCK_WORK: u64 = 3_000;

/// A buffer of the image's exact size, filled from its start.
pub(super) struct Output<'a> {
    bytes: &'a mut [u8],
    written: usize,
    /// The farthest a match may reach back, from the zlib header.
    window: usize,
}

impl<'a> Output<'a> {
    pub(super) fn new(bytes: &'a mut [u8]) -> Self {
        Self {
            bytes,
            written: 0,
            window: 1 << 15,
        }
    }

    /// [`PngError::Long`] when the buffer is full.
    fn byte(&mut self, byte: u8) -> Result<(), PngError> {
        let slot = self.bytes.get_mut(self.written).ok_or(PngError::Long)?;
        *slot = byte;
        self.written += 1;
        Ok(())
    }

    /// [`PngError::Long`], and nothing written, when they do not fit.
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), PngError> {
        let end = self.written + bytes.len();
        let slots = self
            .bytes
            .get_mut(self.written..end)
            .ok_or(PngError::Long)?;
        slots.copy_from_slice(bytes);
        self.written = end;
        Ok(())
    }

    fn copy(&mut self, distance: usize, len: usize) -> Result<(), PngError> {
        copy_match(self.bytes, self.written, distance, len, self.window)?;
        self.written += len;
        Ok(())
    }

    fn is_full(&self) -> bool {
        self.written == self.bytes.len()
    }
}

/// Most bytes a match's copy may write past its end.
const COPY_OVERRUN: usize = 15;

/// Copies up to `end` from `distance` back in pieces of `N` bytes. `distance` must be at least `N`,
/// so that a piece reads only bytes already written. The last piece may write up to `N - 1` bytes
/// past `end`. The inflater overwrites those later, or refuses the stream for ending short.
#[inline(always)]
fn copy_pieces<const N: usize>(bytes: &mut [u8], mut at: usize, distance: usize, end: usize) {
    while at < end {
        let from = at - distance;
        bytes.copy_within(from..from + N, at);
        at += N;
    }
}

/// For each distance under 16, a multiple of it that is at least 16. A match repeats at that
/// distance too.
const FAR: [u8; 16] = [
    16, 16, 16, 18, 16, 20, 18, 21, 16, 18, 20, 22, 24, 26, 28, 30,
];

/// Copies a match of `len` bytes from `distance` back. [`PngError::Deflate`] when that is before
/// the start or past `window`, [`PngError::Long`] when it does not fit.
///
/// Pieces of 16 or 8 bytes are faster than a `memcpy` call for such short copies. The end of the
/// buffer, which has no room for an overrun, goes byte by byte.
#[inline(always)]
fn copy_match(
    bytes: &mut [u8],
    written: usize,
    distance: usize,
    len: usize,
    window: usize,
) -> Result<(), PngError> {
    if distance > written || distance > window {
        return Err(PngError::Deflate);
    }
    let end = written + len;
    if end > bytes.len() {
        return Err(PngError::Long);
    }
    if end + COPY_OVERRUN > bytes.len() {
        copy_pieces::<1>(bytes, written, distance, end);
    } else if distance >= 16 {
        copy_pieces::<16>(bytes, written, distance, end);
    } else if distance >= 8 && len <= 32 {
        copy_pieces::<8>(bytes, written, distance, end);
    } else {
        let far = usize::from(FAR[distance]);
        let repeats = end.min(written + far - distance);
        copy_pieces::<1>(bytes, written, distance, repeats);
        copy_pieces::<16>(bytes, repeats, far, end);
    }
    Ok(())
}

/// Reads the image data across its chunks, from the lowest bit of each byte up.
pub(super) struct Bits<'a> {
    data: ImageData<'a>,
    part: &'a [u8],
    held: u64,
    count: u32,
}

impl<'a> Bits<'a> {
    fn new(data: ImageData<'a>) -> Self {
        Self {
            data,
            part: &[],
            held: 0,
            count: 0,
        }
    }

    fn next_byte(&mut self) -> Option<u8> {
        loop {
            if let Some((&byte, rest)) = self.part.split_first() {
                self.part = rest;
                return Some(byte);
            }
            self.part = self.data.next_part()?;
        }
    }

    /// Holds at least 56 bits, or every bit left.
    #[inline]
    fn refill(&mut self) {
        if let Some(word) = self.part.first_chunk::<8>() {
            let bytes = (63 - self.count) / 8;
            let fresh = u64::from_le_bytes(*word) & ((1u64 << (bytes * 8)) - 1);
            self.held |= fresh << self.count;
            self.count += bytes * 8;
            self.part = &self.part[bytes as usize..];
            return;
        }
        while self.count <= 56 {
            let Some(byte) = self.next_byte() else {
                return;
            };
            self.held |= u64::from(byte) << self.count;
            self.count += 8;
        }
    }

    /// The next `n` bits (at most 32) without consuming them, zeros past the end of the data.
    #[inline]
    pub(super) fn peek(&mut self, n: u32) -> u32 {
        if self.count < n {
            self.refill();
        }
        (self.held & ((1u64 << n) - 1)) as u32
    }

    /// Consumes `n` bits (at most 32). [`PngError::Truncated`] past the end.
    #[inline]
    pub(super) fn skip(&mut self, n: u32) -> Result<(), PngError> {
        if self.count < n {
            self.refill();
            if self.count < n {
                return Err(PngError::Truncated);
            }
        }
        self.held >>= n;
        self.count -= n;
        Ok(())
    }

    /// The next `n` bits (at most 32), the first read lowest.
    #[inline]
    pub(super) fn take(&mut self, n: u32) -> Result<u32, PngError> {
        let value = self.peek(n);
        self.skip(n)?;
        Ok(value)
    }

    fn align(&mut self) {
        let partial = self.count % 8;
        self.held >>= partial;
        self.count -= partial;
    }

    /// Appends the next `len` bytes to `out`. Call [`Bits::align`] first.
    fn copy_bytes(&mut self, mut len: usize, out: &mut Output<'_>) -> Result<(), PngError> {
        while len > 0 && self.count >= 8 {
            out.byte(self.take(8)? as u8)?;
            len -= 1;
        }
        while len > 0 {
            if self.part.is_empty() {
                self.part = self.data.next_part().ok_or(PngError::Truncated)?;
                continue;
            }
            let (now, rest) = self.part.split_at(len.min(self.part.len()));
            out.bytes(now)?;
            self.part = rest;
            len -= now.len();
        }
        Ok(())
    }
}

/// Inflates `data` into `out`, which must end exactly full, in at most `blocks` blocks. The codes
/// of each dynamic block are counted in `work`. The caller counts the input and the output.
pub(super) fn inflate(
    data: ImageData<'_>,
    out: &mut Output<'_>,
    blocks: usize,
    checksums: Checksums,
    work: &Work,
) -> Result<(), PngError> {
    let mut bits = Bits::new(data);
    // Rebuilt in place for each dynamic block.
    let mut lit = Literals::empty(Meaning::Literal);
    let mut dist = Distances::empty(Meaning::Distance);
    let (cmf, flg) = (bits.take(8)?, bits.take(8)?);
    let check_fails = checksums == Checksums::Verify && (cmf * 256 + flg) % 31 != 0;
    if cmf & 0x0F != 8 || cmf >> 4 > 7 || flg & 0x20 != 0 || check_fails {
        return Err(PngError::Deflate);
    }
    // 2^(CINFO + 8) bytes. No match may reach further, as in zlib.
    out.window = 1 << ((cmf >> 4) + 8);
    for block in 1.. {
        if block > blocks {
            return Err(PngError::TooManyBlocks);
        }
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => stored(&mut bits, out)?,
            1 => {
                let (lit, dist) = fixed_codes()?;
                codes(&mut bits, out, lit, dist)?;
            }
            2 => {
                work.spend(DYNAMIC_BLOCK_WORK);
                dynamic_codes(&mut bits, &mut lit, &mut dist)?;
                codes(&mut bits, out, &lit, &dist)?;
            }
            _ => return Err(PngError::Deflate),
        }
        if last {
            break;
        }
    }
    if !out.is_full() {
        return Err(PngError::Short);
    }
    bits.align();
    let mut adler = 0u32;
    for _ in 0..4 {
        adler = (adler << 8) | bits.take(8)?;
    }
    let stored = || adler32(out.bytes);
    if checksums == Checksums::Verify && adler != super::stage(super::Stage::Adler, stored) {
        return Err(PngError::Adler);
    }
    Ok(())
}

/// A stored block: its length, the length's complement, and the bytes.
fn stored(bits: &mut Bits<'_>, out: &mut Output<'_>) -> Result<(), PngError> {
    bits.align();
    let len = bits.take(16)?;
    if bits.take(16)? != !len & 0xFFFF {
        return Err(PngError::Deflate);
    }
    bits.copy_bytes(len as usize, out)
}

/// The base length of each length symbol 257 to 285, and its extra bits.
const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
/// The base distance of each distance symbol 0 to 29, and its extra bits.
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// A byte (0 to 255), the end of the block (256), a length (257 to 285) or nothing (286 and 287).
#[inline]
pub(super) fn literal_meaning(symbol: u16) -> Entry {
    let at = usize::from(symbol.wrapping_sub(257));
    match symbol {
        0..=255 => entry(LITERAL, 0, u32::from(symbol)),
        256 => entry(END, 0, 0),
        _ => match (LENGTH_BASE.get(at), LENGTH_EXTRA.get(at)) {
            (Some(&base), Some(&extra)) => entry(MATCH, u32::from(extra), u32::from(base)),
            _ => entry(UNUSED, 0, 0),
        },
    }
}

/// A distance (0 to 29) or nothing (30 and 31).
#[inline]
pub(super) fn distance_meaning(symbol: u16) -> Entry {
    let at = usize::from(symbol);
    match (DISTANCE_BASE.get(at), DISTANCE_EXTRA.get(at)) {
        (Some(&base), Some(&extra)) => entry(MATCH, u32::from(extra), u32::from(base)),
        _ => entry(UNUSED, 0, 0),
    }
}

type Literals = Huffman<LITERAL_TABLE>;
type Distances = Huffman<DISTANCE_TABLE>;

const MAX_MATCH: usize = 258;

/// Reads a block's symbols to its end. [`codes_fast`] reads most of them. Near the end of the data
/// or the image they are read one at a time with every read checked.
fn codes(
    bits: &mut Bits<'_>,
    out: &mut Output<'_>,
    lit: &Literals,
    dist: &Distances,
) -> Result<(), PngError> {
    loop {
        if codes_fast(bits, out, lit, dist)? {
            return Ok(());
        }
        let symbol = lit.read(bits)?;
        match symbol & KIND {
            LITERAL => {
                out.byte(value(symbol) as u8)?;
                if symbol & PAIR != 0 {
                    out.byte((symbol >> 24) as u8)?;
                }
            }
            MATCH => {
                let len = value(symbol) + bits.take(extra(symbol))?;
                let distance = dist.read(bits)?;
                if distance & KIND != MATCH {
                    return Err(PngError::Deflate);
                }
                let distance = value(distance) + bits.take(extra(distance))?;
                out.copy(distance as usize, len as usize)?;
            }
            END => return Ok(()),
            _ => return Err(PngError::Deflate),
        }
    }
}

/// Most bytes one turn of [`codes_fast`] writes: three pairs of literals, or two pairs and the
/// longest match with its overrun.
const TURN: usize = 4 + MAX_MATCH + COPY_OVERRUN;

/// Reads symbols unchecked while the chunk holds 16 more bytes and the output has room for a
/// [`TURN`], like zlib's `inflate_fast`. A refill gives 56 bits, enough for three codes, or for a
/// length's extra bits with a distance's code and extra bits (5 + 15 + 13).
///
/// The state is kept in locals so that it stays in registers. Returns true at the end of the block,
/// and false when the checked reads must go on.
fn codes_fast(
    bits: &mut Bits<'_>,
    out: &mut Output<'_>,
    lit: &Literals,
    dist: &Distances,
) -> Result<bool, PngError> {
    let mut fast = Fast {
        part: bits.part,
        held: bits.held,
        count: bits.count,
    };
    let mut written = out.written;
    let result = loop {
        if fast.part.len() < 16 || out.bytes.len() - written < TURN {
            break Ok(false);
        }
        // Up to three codes from one refill, at most 45 bits.
        fast.refill();
        let mut symbol = fast.code(lit);
        let mut codes_left = 2;
        while symbol & KIND == LITERAL {
            written += put_literals(out.bytes, written, symbol);
            if codes_left == 0 {
                break;
            }
            symbol = fast.code(lit);
            codes_left -= 1;
        }
        match symbol & KIND {
            LITERAL => {}
            MATCH => {
                fast.refill();
                let len = (value(symbol) + fast.take(extra(symbol))) as usize;
                let distance = fast.code(dist);
                if distance & KIND != MATCH {
                    break Err(PngError::Deflate);
                }
                let distance = (value(distance) + fast.take(extra(distance))) as usize;
                if let Err(error) = copy_match(out.bytes, written, distance, len, out.window) {
                    break Err(error);
                }
                written += len;
            }
            END => break Ok(true),
            _ => break Err(PngError::Deflate),
        }
    };
    (bits.part, bits.held, bits.count) = (fast.part, fast.held, fast.count);
    // [`Fast::refill`] leaves bits above the count that belong to bytes still in `part`. A stored
    // block moves `part` past them, and the next refill would OR its own bits onto them.
    bits.held &= (1u64 << bits.count) - 1;
    out.written = written;
    result
}

/// Writes the literal of `entry`, and the second of a [`PAIR`], and returns how many. Without a
/// branch, so the byte after a single literal is written too and overwritten later. [`codes_fast`]
/// leaves room for both.
#[inline(always)]
fn put_literals(bytes: &mut [u8], at: usize, entry: Entry) -> usize {
    bytes[at..at + 2].copy_from_slice(&(value(entry) as u16).to_le_bytes());
    1 + usize::from(entry & PAIR != 0)
}

struct Fast<'a> {
    part: &'a [u8],
    held: u64,
    count: u32,
}

impl<'a> Fast<'a> {
    /// Refills to at least 56 bits without a branch. The bits above the count are the stream's next
    /// bits, which the next refill ORs in again unchanged.
    #[inline(always)]
    fn refill(&mut self) {
        let Some(word) = self.part.first_chunk::<8>() else {
            return;
        };
        let bytes = (63 - self.count) / 8;
        self.held |= u64::from_le_bytes(*word) << self.count;
        self.count += bytes * 8;
        self.part = &self.part[bytes as usize..];
    }

    /// Reads `n` bits, which must be held.
    #[inline(always)]
    fn take(&mut self, n: u32) -> u32 {
        debug_assert!(n <= self.count, "a read past the bits held");
        let value = (self.held & ((1u64 << n) - 1)) as u32;
        self.held >>= n;
        self.count -= n;
        value
    }

    /// The next code's [`Entry`], or [`UNUSED`] for bits that are no code. At least 15 bits must be
    /// held.
    #[inline(always)]
    fn code<const N: usize>(&mut self, code: &Huffman<N>) -> Entry {
        let entry = code.lookup(self.held);
        if entry == 0 {
            return UNUSED;
        }
        // A shift reads the entry's low 6 bits, which are the code's length.
        self.held = self.held.wrapping_shr(entry);
        self.count -= entry & 15;
        entry
    }
}

/// The fixed codes (RFC 1951, 3.2.6), built once per process.
fn fixed_codes() -> Result<&'static (Literals, Distances), PngError> {
    static FIXED: OnceLock<Option<(Literals, Distances)>> = OnceLock::new();
    let made = FIXED.get_or_init(|| {
        let mut lit = [8u8; MAX_SYMBOLS];
        lit[144..256].fill(9);
        lit[256..280].fill(7);
        let lit = Huffman::new(&lit, Gaps::OneBitCode, Meaning::Literal).ok()?;
        let dist = Huffman::new(&[5; 32], Gaps::OneBitCode, Meaning::Distance).ok()?;
        Some((lit, dist))
    });
    made.as_ref().ok_or(PngError::Deflate)
}

/// The order in which the code length code's lengths are sent (RFC 1951, 3.2.7).
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Reads a dynamic block's header and builds its codes. Refuses what zlib refuses: more than 286
/// literal and length codes or 30 distance codes, a repeat with nothing before it or past the
/// counts, and no code for the end of the block.
fn dynamic_codes(
    bits: &mut Bits<'_>,
    lit: &mut Literals,
    dist: &mut Distances,
) -> Result<(), PngError> {
    let literals = bits.take(5)? as usize + 257;
    let distances = bits.take(5)? as usize + 1;
    let code_lengths = bits.take(4)? as usize + 4;
    if literals > 286 || distances > 30 {
        return Err(PngError::Deflate);
    }
    let mut cl = [0u8; 19];
    for &symbol in &CODE_LENGTH_ORDER[..code_lengths] {
        cl[symbol] = bits.take(3)? as u8;
    }
    let cl = Huffman::<CODE_LENGTH_TABLE>::new(&cl, Gaps::None, Meaning::Plain)?;
    let total = literals + distances;
    let mut lengths = [0u8; 286 + 30];
    let mut at = 0;
    while at < total {
        let symbol = value(cl.read(bits)?);
        let (length, repeat) = match symbol {
            0..=15 => (symbol as u8, 1),
            16 => {
                let previous = at.checked_sub(1).map(|p| lengths[p]);
                (previous.ok_or(PngError::Deflate)?, 3 + bits.take(2)?)
            }
            17 => (0, 3 + bits.take(3)?),
            _ => (0, 11 + bits.take(7)?),
        };
        let end = at + repeat as usize;
        let run = lengths.get_mut(at..end).filter(|_| end <= total);
        run.ok_or(PngError::Deflate)?.fill(length);
        at = end;
    }
    // The end of a block needs a code.
    if lengths[256] == 0 {
        return Err(PngError::Deflate);
    }
    lit.build(&lengths[..literals], Gaps::OneBitCode)?;
    dist.build(&lengths[literals..total], Gaps::OneBitCode)
}

/// The Adler-32 of `bytes` (RFC 1950, 8.2), 8 bytes at a time in 64-bit integers.
///
/// 5,552 bytes is the longest block whose sums stay within 32 bits. `sums[k]` holds two 32-bit
/// lanes, the bytes at places `k` and `k + 4` of each word, and `before[k]` sums what the lanes
/// held before each word. Per word, `b` gains 8 times `a`, 8 times the bytes of all earlier words,
/// and each byte weighted 8 down to 1 by its place.
pub(super) fn adler32(bytes: &[u8]) -> u32 {
    const MODULUS: u64 = 65_521;
    let (mut a, mut b) = (1u64, 0u64);
    for block in bytes.chunks(5552) {
        let (words, rest) = block.as_chunks::<8>();
        let (mut sums, mut before) = ([0u64; 4], [0u64; 4]);
        for run in words.chunks(ADLER_RUN) {
            add_run(run, &mut sums, &mut before);
        }
        let (sum, earlier, weighted) = lane_totals(sums, before);
        b += words.len() as u64 * 8 * a + 8 * earlier + weighted;
        a += sum;
        for &byte in rest {
            a += u64::from(byte);
            b += a;
        }
        a %= MODULUS;
        b %= MODULUS;
    }
    ((b << 16) | a) as u32
}

/// Words whose sums fit 16-bit lanes: at most 16 * 255 per place, and 255 * (0 + 1 + ... + 15) =
/// 30,600 for what the lanes held before each word.
const ADLER_RUN: usize = 16;

/// Adds up to [`ADLER_RUN`] words in 16-bit lanes and widens the totals into `sums` and `before`.
/// Each of these words also had all of `sums` before it.
#[inline(always)]
fn add_run(run: &[[u8; 8]], sums: &mut [u64; 4], before: &mut [u64; 4]) {
    /// The low byte of each 16-bit lane.
    const BYTES: u64 = 0x00FF_00FF_00FF_00FF;
    /// The low half of each 32-bit lane.
    const HALVES: u64 = 0x0000_FFFF_0000_FFFF;
    let (mut even, mut odd, mut even_before, mut odd_before) = (0u64, 0u64, 0u64, 0u64);
    for word in run {
        let x = u64::from_le_bytes(*word);
        even_before += even;
        odd_before += odd;
        even += x & BYTES;
        odd += (x >> 8) & BYTES;
    }
    // Places 0 and 4, 1 and 5, 2 and 6, 3 and 7, as in `sums`.
    let widen = |even: u64, odd: u64| {
        [
            even & HALVES,
            odd & HALVES,
            (even >> 16) & HALVES,
            (odd >> 16) & HALVES,
        ]
    };
    let (run_sums, run_before) = (widen(even, odd), widen(even_before, odd_before));
    let words = run.len() as u64;
    for k in 0..4 {
        before[k] += words * sums[k] + run_before[k];
        sums[k] += run_sums[k];
    }
}

/// The sum of the bytes, of what the lanes held before each word, and of the bytes weighted 8 down
/// to 1 by their place.
fn lane_totals(sums: [u64; 4], before: [u64; 4]) -> (u64, u64, u64) {
    let (mut sum, mut earlier, mut weighted) = (0, 0, 0);
    for k in 0..4 {
        let (low, high) = (sums[k] & 0xFFFF_FFFF, sums[k] >> 32);
        sum += low + high;
        earlier += (before[k] & 0xFFFF_FFFF) + (before[k] >> 32);
        weighted += (8 - k as u64) * low + (4 - k as u64) * high;
    }
    (sum, earlier, weighted)
}
